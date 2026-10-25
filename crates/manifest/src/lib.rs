//! Release model for OpenGrid plugins. Versions, assets and the checksums and highlights that go
//! with a release. Pure logic with no network or file access, so it is tested on fixtures.

pub mod checksum;
pub mod classify;
pub mod manifest;
pub mod model;
pub mod notes;
pub mod version;

pub use classify::{Arch, Kind, Platform};
pub use manifest::{parse_any, ArchiveEntry, InstallEntry, Manifest, ManifestError, ManifestV2, PluginManifest, SCHEMA, SCHEMA_BUNDLES};
pub use model::{changes_since, resolve, status, Asset, HighlightSource, PluginRelease, RawAsset, RawRelease, ResolveError, Status};
pub use version::Version;
