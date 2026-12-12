# 格城 v0.0.0.2 IPC 与工程接口确认

本文件是 `v0.0.0.2` 的接口确认定论（架构师，2026-12-12），口径遵循
`docs/tech-architecture.md`（§5.2/§5.3、§8.1/§8.3/§8.4、§10.4）、
`docs/sim-rules.md`（§4、§7.5）、`docs/ipc-v0.0.0.1.md` 与 `.worktrees/pm-0002/docs/iterations/v0.0.0.2.md` §2.3。
上一版 tag `v0.0.0.1` 打好之前，本版任何改动不进 `main`：本版工作从 `37429bd` 切
`dev/0.0.0.2-arch`（架构）、各角色自切本角色分支，合入时再依次并入 `main`。

## 1. sim-protocol 不变：本版用到的既有类型

`SimCommand` / `CommandResult` / `CommandErrorCode` / `generated.ts` 本版**不增删字段、不改形状**，
`pnpm export-types` 应无漂移。各角色按下列既有定义实现：

- `PlaceRoadPath { start, end, bend }`：`bend: BendDirection = "horizontal_first" | "vertical_first"`。
  0.0.0.2 起放开 `start != end` 的拖拽（0.0.0.1 的 `UnsupportedInVersion { feature: "drag_road_path" }` 拦截取消）。
  一条指令只发一次，内核按 §5.3 批量规则一次校验、原子扣款、`accepted_tiles`/`rejected_tiles` 各归其类。
- `BulldozeRect { start, end }`：框选矩形两角（顺序不约定，内核归一化）。拆除返还时
  `CommandResult.total_cost_cents` 为**负数**（返还额，如 −30000 = 返还 ¥300），前端安全整数复核须允许负费用；
  国库为 ¥0 时照常可拆（sim-rules §7.5）。
- 指令级错误码（`CommandResult.error`，tagged union）：`InsufficientFunds { needed_cents, available_cents }`、
  `Bankrupt`（不带金额）、`TooManyTiles { count, max }`（展开 > 4,096 格整条拒绝，`max = 4096`）。
- 格级跳过原因（`RejectedTile.reason`）：`occupied`、`out_of_bounds` 等既有 snake_case 变体，不新增。

## 2. 本版裁定（产品经理 2026-12-12 提出，本确认采用）

1. **国库正好 ¥0**：内核按 sim-rules §7.5 返回 `Bankrupt`（不带金额），内核不改；
   界面文案定为「国库已用完，无法建造」。资金不足（国库 > 0 但不够）仍走 `InsufficientFunds`，
   界面提示「资金不足（还差 ¥X）」，X = `needed_cents − available_cents` 以元显示（sim-rules §1.1），以 `CommandResult` 为准、不自行推算。
2. **拖拽折弯默认**：默认先横后竖（`horizontal_first`）；拖拽中按 `Tab` 翻转一次（再按翻回）；
   每次新拖拽都从默认方向开始。松手发出的 `bend` 必须与预览一致；拖拽中 `Esc`/右键取消不发指令（tech §8.4）。
3. **版本号进位归架构**：接口确认时由架构师执行一次 `node scripts/version.mjs bump d`（0.0.0.1 → 0.0.0.2），
   后端、前端不再各自改版本号。

## 3. 唯一新增接口面：`getFpsStats` 补字段（tech §10.4）

共享调试接口 `FpsStats`（`packages/shared-protocol/src/bridge.ts`）补齐三字段，运行时
`RendererFpsStats` 原已返回同样三项，本次仅把共享类型与运行时对齐（前端本版可删子类重复声明）：

```ts
export interface FpsStats {
  currentFps: number;
  avgFps: number;
  frameCount: number;
  lastFrameMs: number;
  p95FrameMs: number;     // 窗口内帧时间 p95（毫秒）
  drawCalls: number;      // 最近一帧 DrawCall 数（§8.1 预算 ≤ 25 以此为准）
  instanceCount: number;  // 实例化网格实例总数
}
getFpsStats(options?: { windowSec?: number }): FpsStats;  // windowSec 默认 60（§10.4）
```

验收 1 的浏览器断言凭此读：注入 1 格与 100 格道路，`drawCalls` 相同、`instanceCount` 随格数增。
字段均为普通计数（非跨 IPC 64 位状态），不进 `generated.ts`、不走安全整数复核。

## 4. 本版新增 `data-testid` 名单（前端实现，测试按此断言）

沿用既有 `hud-treasury`、`tool-road`、`build-island`、`hud-*`，新增：

| testid | 元素 | 说明 |
| :--- | :--- | :--- |
| `tool-bulldoze` | 推土机工具按钮 | 与 `tool-road` 并列于建造浮岛 |
| `bulldoze-confirm` | 轻确认框容器 | 框选 ≥5 格可拆格或含 2×2 设施时出现，框旁弹出 |
| `bulldoze-confirm-count` | 确认框内格数文本 | 显示将被拆除的格数（按最近快照数可拆格） |
| `btn-bulldoze-confirm` | 确认按钮 | 点击后才发 1 条 `BulldozeRect` |
| `btn-bulldoze-cancel` | 取消按钮 | 点击后零改动、不发指令 |
| `build-preview` | 拖拽/框选预览条 | 显示预计造价或返还、资金不足时变红并显示还差金额；DOM 浮层，画布内虚影仍走 canvas |

提示类消息沿用现有 toast（`role="status"`）；toast 容器实现时加 `data-testid="status-toast"`，
验收 3 按文案「资金不足（还差 ¥766）」/「国库已用完，无法建造」断言。

## 5. 各角色切分支点

后端、前端、测试从本分支的接口确认提交（`dev/0.0.0.2-arch` HEAD）切各自的 `dev/0.0.0.2-*` 分支开工，
版本号已在本分支进为 `0.0.0.2`，各分支不要再改版本号。合入 `main` 前提：`main` 上已有 tag `v0.0.0.1`。
