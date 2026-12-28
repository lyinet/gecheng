use gecheng_desktop_lib::service::{SimService, DEFAULT_CITY_SEED};
use sim_core::preset_maps;
use sim_protocol::types::{IpcErrorCode, SimCommand, SimSpeed};

fn advance_state_seq(service: &mut SimService) {
    service
        .dispatch(SimCommand::SetTaxRates {
            r: Some(10),
            c: None,
            i: None,
        })
        .unwrap();
}

#[test]
fn map_presets_are_listed_in_stable_order() {
    let service = SimService::new(DEFAULT_CITY_SEED, "city-list").unwrap();
    let presets = service.list_map_presets();
    assert_eq!(
        presets
            .iter()
            .map(|preset| (preset.id.as_str(), preset.name.as_str()))
            .collect::<Vec<_>>(),
        vec![
            ("plain", "平地"),
            ("coastal_plain", "滨海平原"),
            ("river_valley", "河谷盆地"),
        ]
    );
}

#[test]
fn new_city_replaces_each_preset_and_broadcasts_full_map() {
    for (map_id, city_name) in [("coastal_plain", "滨海城"), ("river_valley", "河谷城")] {
        let mut service = SimService::new(DEFAULT_CITY_SEED, "city-new").unwrap();
        let before_epoch = service.engine().city_epoch();
        let outcome = service.new_city(city_name, map_id, "0.0.0.1").unwrap();
        let snapshot = &outcome.response.snapshot;

        assert_eq!(snapshot.city_name, city_name);
        assert_eq!(snapshot.map_id, map_id);
        assert!(snapshot.city_epoch > before_epoch);
        assert_eq!(snapshot.state_seq, 0);
        assert_eq!(snapshot.hud.speed, SimSpeed::Paused);
        assert_eq!(snapshot.hud.treasury_cents, 5_000_000);
        assert_eq!(
            (snapshot.hud.year, snapshot.hud.month, snapshot.hud.day),
            (1, 1, 1)
        );
        assert_eq!(outcome.frame.dirty_tiles.len(), 4096);
        assert_eq!(outcome.frame.dirty_tiles, snapshot.tiles);
        assert_eq!(snapshot.tiles, preset_maps::generate(map_id).unwrap());
        assert!(!service.has_unsaved_progress());
    }
}

#[test]
fn new_city_normalizes_names_and_rejects_invalid_requests_atomically() {
    let mut service = SimService::new(DEFAULT_CITY_SEED, "city-invalid").unwrap();
    service.new_city("  初始城　", "plain", "0.0.0.1").unwrap();
    advance_state_seq(&mut service);
    let before_hash = service.engine().compute_state_hash();
    let before_epoch = service.engine().city_epoch();
    let before_seq = service.engine().state_seq();
    let before_unsaved = service.has_unsaved_progress();

    for (city_name, map_id) in [
        ("城".repeat(17), "plain".to_string()),
        ("state_seq".to_string(), "plain".to_string()),
        ("合法城".to_string(), "unknown".to_string()),
    ] {
        let error = service
            .new_city(&city_name, &map_id, "0.0.0.1")
            .unwrap_err();
        assert_eq!(error.code, IpcErrorCode::InvalidArgument);
        assert_eq!(service.engine().compute_state_hash(), before_hash);
        assert_eq!(service.engine().city_epoch(), before_epoch);
        assert_eq!(service.engine().state_seq(), before_seq);
        assert_eq!(service.has_unsaved_progress(), before_unsaved);
    }

    let normalized = service.new_city("  ", "plain", "0.0.0.1").unwrap();
    assert_eq!(normalized.response.snapshot.city_name, "格城");
    let sixteen = "城".repeat(16);
    assert_eq!(
        service
            .new_city(&sixteen, "plain", "0.0.0.1")
            .unwrap()
            .response
            .snapshot
            .city_name,
        sixteen
    );
}

#[test]
fn preset_city_save_and_load_preserves_identity_and_terrain() {
    let mut service = SimService::new(DEFAULT_CITY_SEED, "city-save").unwrap();
    let created = service
        .new_city("滨河新城", "river_valley", "0.0.0.1")
        .unwrap();
    let expected = created.response.snapshot;
    service
        .save_slot("slot-1", "0.0.0.1", 1_800_000_000_000)
        .unwrap();
    service.new_city("另一座城", "plain", "0.0.0.1").unwrap();

    let loaded = service.load_slot("slot-1", "0.0.0.1").unwrap();
    assert_eq!(loaded.response.snapshot.city_name, expected.city_name);
    assert_eq!(loaded.response.snapshot.map_id, expected.map_id);
    assert_eq!(loaded.response.snapshot.tiles, expected.tiles);
    assert_eq!(loaded.frame.dirty_tiles.len(), 4096);
}
