//! 热搜与提案改写共用进程内滚动配额。节拍线程只领取任务，不读配置或等待网络。

use std::collections::VecDeque;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

use crate::ai_rewrite::{rewrite_headlines, rewrite_proposal, RewriteResult, RewriteSource};
use crate::ai_secrets::AiSecretsStore;
use crate::service::{BuzzTask, ProposalRewriteTask, SimService};

const WINDOW_MS: u64 = 3_600_000;
const MAX_CALLS: usize = 15;

pub(crate) struct BuzzWindow {
    now_ms: Box<dyn Fn() -> u64 + Send + Sync>,
    calls: Mutex<VecDeque<u64>>,
}

impl BuzzWindow {
    pub(crate) fn new(now_ms: impl Fn() -> u64 + Send + Sync + 'static) -> Self {
        Self {
            now_ms: Box::new(now_ms),
            calls: Mutex::new(VecDeque::with_capacity(MAX_CALLS)),
        }
    }

    pub(crate) fn admit(&self) -> bool {
        let Ok(mut calls) = self.calls.lock() else {
            return false;
        };
        let now = (self.now_ms)();
        while calls
            .front()
            .is_some_and(|&t| now.saturating_sub(t) >= WINDOW_MS)
        {
            calls.pop_front();
        }
        if calls.len() >= MAX_CALLS {
            return false;
        }
        calls.push_back(now);
        true
    }

    // 调度器只允许一个在途任务。网关在扣每日次数前就回退时，撤销此次预留。
    fn cancel_unsent(&self) {
        if let Ok(mut calls) = self.calls.lock() {
            calls.pop_back();
        }
    }
}

pub struct BuzzScheduler {
    store: Arc<AiSecretsStore>,
    window: Arc<BuzzWindow>,
    worker: Option<JoinHandle<()>>,
}

impl BuzzScheduler {
    pub(crate) fn new(store: Arc<AiSecretsStore>) -> Self {
        let start = Instant::now();
        Self {
            store,
            window: Arc::new(BuzzWindow::new(move || start.elapsed().as_millis() as u64)),
            worker: None,
        }
    }

    /// 两端均在 pump 解锁后调用。服务或后台线程正忙时，留到下次节拍再领取。
    pub fn dispatch<S: Send + Sync + 'static>(
        &mut self,
        state: &Arc<S>,
        service: fn(&S) -> &Mutex<SimService>,
    ) {
        if self
            .worker
            .as_ref()
            .is_some_and(|worker| !worker.is_finished())
        {
            return;
        }
        let (buzz, proposal) = {
            let Ok(mut sim) = service(state).try_lock() else {
                return;
            };
            (sim.take_buzz_task(), sim.take_proposal_task())
        };
        if buzz.is_none() && proposal.is_none() {
            return;
        }
        let state = Arc::clone(state);
        let store = Arc::clone(&self.store);
        let window = Arc::clone(&self.window);
        self.worker = std::thread::Builder::new()
            .name("ai-buzz".into())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                runtime.block_on(async {
                    let sim = service(&state);
                    if let Some(task) = buzz {
                        process_buzz(sim, task, Arc::clone(&store), &window).await;
                    }
                    if let Some(task) = proposal {
                        process_proposal(sim, task, store, &window).await;
                    }
                });
            })
            .ok();
    }
}

pub(crate) async fn process_buzz(
    service: &Mutex<SimService>,
    task: BuzzTask,
    store: Arc<AiSecretsStore>,
    window: &BuzzWindow,
) {
    if task.candidates.len() < 2 {
        return;
    }
    let request = rewrite_headlines(store.clone(), &task.candidates, Some(&task.city_id));
    let Some(result) = admitted_rewrite(service, &store, window, request).await else {
        return;
    };
    if let Ok(mut sim) = service.lock() {
        sim.apply_buzz_rewrite(&task, result);
    }
}

pub(crate) async fn process_proposal(
    service: &Mutex<SimService>,
    task: ProposalRewriteTask,
    store: Arc<AiSecretsStore>,
    window: &BuzzWindow,
) {
    if !task
        .candidates
        .iter()
        .any(|item| item.template_id == task.selected_template_id)
    {
        return;
    }
    let request = rewrite_proposal(
        store.clone(),
        &task.candidates,
        &task.selected_template_id,
        Some(&task.city_id),
    );
    let Some(result) = admitted_rewrite(service, &store, window, request).await else {
        return;
    };
    if let Ok(mut sim) = service.lock() {
        sim.apply_proposal_rewrite(&task, result);
    }
}

// 每个请求独立检查配额，通过后才轮询请求。只有未发出的本地回退可撤销预留。
async fn admitted_rewrite<T>(
    service: &Mutex<SimService>,
    store: &AiSecretsStore,
    window: &BuzzWindow,
    request: impl Future<Output = RewriteResult<T>>,
) -> Option<RewriteResult<T>> {
    let (view, _) = store.load_view().ok()?;
    let config = view.config;
    if !view.key_configured
        || !config.enabled
        || config.daily_limit == 0
        || config.base_url.trim().is_empty()
        || config.model.trim().is_empty()
    {
        return None;
    }
    let usage = store.quota.usage_today(config.daily_limit).ok()?;
    if u64::from(usage.used_today) >= u64::from(config.daily_limit) || !window.admit() {
        return None;
    }
    let index = service.lock().ok().and_then(|sim| sim.playtest_index());
    let result = request.await;
    if result.source != RewriteSource::Remote {
        // 沿用 B6 的发送判据。占用配额后失败回退也算一次远端调用。
        let after = store.quota.usage_today(config.daily_limit).ok()?;
        if after.used_today == usage.used_today {
            window.cancel_unsent();
        }
        if after.used_today <= usage.used_today {
            return None;
        }
    }
    if index.is_some() {
        if let Ok(mut sim) = service.lock() {
            sim.count_ai(index, &sim_protocol::AdvisorMode::RemoteLlm);
        }
    }
    (result.source == RewriteSource::Remote).then_some(result)
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc;

    impl BuzzScheduler {
        pub(crate) async fn finish_for_test(self) -> Arc<BuzzWindow> {
            let worker = self.worker.unwrap();
            // 本地响应服务也在测试运行时上，等待工作线程时需让它继续处理请求。
            tokio::task::spawn_blocking(move || worker.join().unwrap())
                .await
                .unwrap();
            self.window
        }
    }

    #[test]
    fn cancelling_an_unsent_call_preserves_earlier_expiry_times() {
        let now = Arc::new(AtomicU64::new(0));
        let clock = now.clone();
        let window = BuzzWindow::new(move || clock.load(Ordering::Relaxed));
        for _ in 1..MAX_CALLS {
            assert!(window.admit());
        }
        now.store(1, Ordering::Relaxed);
        assert!(window.admit());
        window.cancel_unsent();
        now.store(2, Ordering::Relaxed);
        assert!(window.admit());
        assert!(!window.admit());

        // 只有最初的十四次应在此刻过期，补入的那次还在窗口内。
        now.store(WINDOW_MS, Ordering::Relaxed);
        for _ in 1..MAX_CALLS {
            assert!(window.admit());
        }
        assert!(!window.admit());
    }

    #[test]
    fn busy_worker_leaves_the_next_issue_for_one_later_dispatch() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(AiSecretsStore::new(dir.path()));
        let mut scheduler = BuzzScheduler::new(store);
        let service = Arc::new(Mutex::new(SimService::first_buzz_for_test()));
        // 用通道控制上个任务的结束时刻，避免依赖线程调度速度。
        let (finish, wait) = mpsc::channel();
        scheduler.worker = Some(std::thread::spawn(move || wait.recv().unwrap()));
        scheduler.dispatch(&service, |sim| sim);
        finish.send(()).unwrap();
        scheduler.worker.take().unwrap().join().unwrap();

        scheduler.dispatch(&service, |sim| sim);
        scheduler.worker.take().unwrap().join().unwrap();
        scheduler.dispatch(&service, |sim| sim);
        assert!(scheduler.worker.is_none());
        assert!(service.lock().unwrap().take_buzz_task().is_none());
        assert!(service.lock().unwrap().take_proposal_task().is_none());
    }
}
