//! Finds bundles in temporary folders laid out like the real plugin folders, and reads their
//! versions. The PE fixtures come from tests/fixtures/make.sh.

use ogpm_manifest::Version;
use ogpm_scan::{installation, pe, Format, Roots, VersionSource};
use std::fs;
use std::path::Path;

fn fixture(name: &str) -> Vec<u8> {
    fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)).expect("fixture")
}

fn roots_for(pairs: &[(Format, &Path)]) -> Roots {
    Roots::new(pairs.iter().map(|(f, p)| (*f, p.to_path_buf())).collect())
}

fn write_info_plist(bundle: &Path, version: &str) {
    let contents = bundle.join("Contents");
    fs::create_dir_all(&contents).unwrap();
    fs::write(
        contents.join("Info.plist"),
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>CFBundleName</key><string>Demo</string>\n<key>CFBundleShortVersionString</key><string>{version}</string>\n</dict></plist>\n"
        ),
    )
    .unwrap();
}

#[test]
fn reads_the_short_version_from_info_plist() {
    let tmp = tempfile::tempdir().unwrap();
    let vst3 = tmp.path().join("VST3");
    fs::create_dir_all(&vst3).unwrap();
    write_info_plist(&vst3.join("Demo.vst3"), "2.3.4");

    let inst = installation(&roots_for(&[(Format::Vst3, &vst3)]), "Demo", "Demo");
    assert!(inst.is_installed());
    assert_eq!(inst.version(), Some(Version::parse("2.3.4").unwrap()));
    assert_eq!(inst.bundles[0].source, Some(VersionSource::InfoPlist));
}

#[test]
fn reads_binary_property_lists_too() {
    let tmp = tempfile::tempdir().unwrap();
    let au = tmp.path().join("Components");
    let bundle = au.join("Demo.component");
    fs::create_dir_all(bundle.join("Contents")).unwrap();
    let mut dict = plist::Dictionary::new();
    dict.insert("CFBundleShortVersionString".into(), plist::Value::String("0.9.1".into()));
    plist::to_file_binary(bundle.join("Contents").join("Info.plist"), &plist::Value::Dictionary(dict)).unwrap();

    let inst = installation(&roots_for(&[(Format::Au, &au)]), "Demo", "Demo");
    assert_eq!(inst.version().unwrap().to_string(), "0.9.1");
}

#[test]
fn mixed_formats_report_the_oldest_and_say_so() {
    let tmp = tempfile::tempdir().unwrap();
    let vst3 = tmp.path().join("VST3");
    let au = tmp.path().join("Components");
    write_info_plist(&vst3.join("Demo.vst3"), "2.0.0");
    write_info_plist(&au.join("Demo.component"), "1.9.0");

    let inst = installation(&roots_for(&[(Format::Vst3, &vst3), (Format::Au, &au)]), "Demo", "Demo");
    assert_eq!(inst.version().unwrap().to_string(), "1.9.0");
    assert_eq!(inst.status(&Version::parse("2.0.0").unwrap()), ogpm_manifest::Status::UpdateAvailable, "the AU still needs 2.0.0");
    assert!(inst.is_mixed());
    assert_eq!(inst.formats(), vec![Format::Vst3, Format::Au]);
}

#[test]
fn windows_module_info_json_is_read_before_the_binary() {
    let tmp = tempfile::tempdir().unwrap();
    let clap = tmp.path().join("VST3");
    let module = clap.join("Demo.vst3");
    fs::create_dir_all(module.join("Contents").join("Resources")).unwrap();
    fs::write(module.join("Contents").join("Resources").join("moduleinfo.json"), r#"{"Name":"Demo","Version":"0.9.1"}"#).unwrap();

    let inst = installation(&roots_for(&[(Format::Vst3, &clap)]), "Demo", "Demo");
    assert_eq!(inst.version().unwrap().to_string(), "0.9.1");
    assert_eq!(inst.bundles[0].source, Some(VersionSource::ModuleInfo));
}

#[test]
fn windows_pe_version_is_read_from_the_module_inside_a_vst3_bundle() {
    let tmp = tempfile::tempdir().unwrap();
    let vst3 = tmp.path().join("VST3");
    let module = vst3.join("Demo.vst3").join("Contents").join("x86_64-win");
    fs::create_dir_all(&module).unwrap();
    fs::write(module.join("Demo.vst3"), fixture("demo_x64.dll")).unwrap();

    let inst = installation(&roots_for(&[(Format::Vst3, &vst3)]), "Demo", "Demo");
    assert_eq!(inst.version().unwrap().to_string(), "1.6.13");
    assert_eq!(inst.bundles[0].source, Some(VersionSource::PeVersionInfo));
}

#[test]
fn a_single_file_clap_plugin_is_read_directly() {
    let tmp = tempfile::tempdir().unwrap();
    let clap = tmp.path().join("CLAP");
    fs::create_dir_all(&clap).unwrap();
    fs::write(clap.join("Demo.clap"), fixture("demo_x86.dll")).unwrap();

    let inst = installation(&roots_for(&[(Format::Clap, &clap)]), "Demo", "Demo");
    assert_eq!(inst.version().unwrap().to_string(), "1.6.13");
}

#[test]
fn pe_reader_handles_both_bit_widths_and_survives_truncation() {
    for name in ["demo_x64.dll", "demo_x86.dll"] {
        let bytes = fixture(name);
        assert_eq!(pe::file_version(&bytes).unwrap().to_string(), "1.6.13", "{name}");
        for cut in (0..bytes.len()).step_by(37) {
            let _ = pe::file_version(&bytes[..cut]);
        }
    }
    assert!(pe::file_version(b"not a program").is_none());
    assert!(pe::file_version(&[]).is_none());
}

#[test]
fn missing_plugins_and_unreadable_copies_are_reported_as_such() {
    let tmp = tempfile::tempdir().unwrap();
    let vst3 = tmp.path().join("VST3");
    fs::create_dir_all(&vst3).unwrap();
    let roots = roots_for(&[(Format::Vst3, &vst3)]);

    let none = installation(&roots, "Demo", "Demo");
    assert!(!none.is_installed());
    assert_eq!(none.version(), None);

    fs::create_dir_all(vst3.join("Demo.vst3").join("Contents")).unwrap();
    let unreadable = installation(&roots, "Demo", "Demo");
    assert!(unreadable.is_installed());
    assert_eq!(unreadable.version(), None);
    assert_eq!(unreadable.status(&Version::parse("1.0").unwrap()), ogpm_manifest::Status::Unknown);
    assert_eq!(none.status(&Version::parse("1.0").unwrap()), ogpm_manifest::Status::NotInstalled);
    assert_eq!(unreadable.bundles[0].source, None);
}

#[test]
fn roots_for_this_platform_are_not_empty() {
    if cfg!(any(target_os = "macos", windows)) {
        assert!(Roots::system().dirs().len() >= 4);
    }
}

#[test]
#[ignore]
fn this_machines_installed_plugins_read_their_versions() {
    let roots = Roots::system();
    for (name, bundle) in [("HybridEQ", "HybridEQ"), ("OpenPreamp", "OpenPreamp"), ("Blue Channel", "Blue Channel"), ("Tube Channel", "Tube Channel")] {
        let inst = installation(&roots, name, bundle);
        println!("{name}: {:?}", inst.bundles.iter().map(|b| (b.format.label(), b.version.as_ref().map(|v| v.to_string()))).collect::<Vec<_>>());
        if inst.is_installed() {
            assert!(inst.version().is_some(), "{name} is installed but its version was not read");
        }
    }
}

