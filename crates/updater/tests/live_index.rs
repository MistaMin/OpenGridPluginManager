//! Reads the real site. Run with `cargo test -p ogpm-updater --test live_index -- --ignored`.

use ogpm_updater::{index, Client};

#[test]
#[ignore = "needs the network"]
fn the_live_site_lists_every_published_plugin() {
    let client = Client::new("ogpm-test");
    let list = index::discover(&client, &index::Index::fetch(&client, "https://opengrid.studio/ogpm").expect("index"));
    for repo in ["MistaMin/HybridEQ", "MistaMin/DualSone", "MistaMin/RadarVU", "MistaMin/WaterChannel"] {
        assert!(list.iter().any(|l| l.repo == repo), "{repo} missing from {list:?}");
    }
    let radar = list.iter().find(|l| l.repo == "MistaMin/RadarVU").unwrap();
    assert_eq!((radar.name.as_str(), radar.bundle.as_str()), ("RadarVU", "RadarVU"));
}
