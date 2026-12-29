//! Client resource loaders & content identity compatibility across 26.2, 26.3, and 26.4 bundles.
extern crate ferrite_client_lib as ferrite_client;

use ferrite_client::{
    assets::Assets,
    block_transform::Transformers,
    content_identity,
    motion::MotionResources,
};
use std::path::PathBuf;

fn resource_dir(version: &str) -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    let dir = PathBuf::from(appdata)
        .join(".ferrite")
        .join("resources")
        .join(version);
    dir.exists().then_some(dir)
}

#[test]
fn client_loaders_and_content_identity_succeed_on_all_bundles() {
    let mut tested = 0;
    for version in ["26.2", "26.3", "26.4"] {
        let Some(root) = resource_dir(version) else {
            continue;
        };
        tested += 1;
        let assets = Assets::load(&root)
            .unwrap_or_else(|err| panic!("Assets::load failed on {version}: {err}"));
        MotionResources::load(&root, &assets)
            .unwrap_or_else(|err| panic!("MotionResources failed on {version}: {err}"));
        Transformers::load(&root, assets.registry)
            .unwrap_or_else(|err| panic!("Transformers::load failed on {version}: {err}"));
        content_identity::identity(&root)
            .unwrap_or_else(|err| panic!("content_identity::identity failed on {version}: {err}"));
    }
    assert!(tested > 0, "expected at least one %APPDATA%\\.ferrite\\resources\\<ver> bundle");
}
