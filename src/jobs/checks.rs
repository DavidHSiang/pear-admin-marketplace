use super::*;
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::SimpleFileOptions};

fn make_zip(padding: usize, entries: usize) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    let text = b"[plugin]\nid='fruit'\nname='fruit'\nversion='0.1.0'\nstandalone=true\n";
    writer.start_file("fruit/plugin.toml", options).unwrap();
    writer.write_all(text).unwrap();
    writer.start_file("fruit/src/mod.rs", options).unwrap();
    let mut remaining = padding.saturating_sub(text.len());
    let block = vec![0; 32 * 1024 * 1024];
    for i in 2..entries {
        writer.start_file(format!("fruit/static/file-{i}"), options).unwrap();
        let n = remaining.min(block.len());
        writer.write_all(&block[..n]).unwrap();
        remaining -= n;
    }
    assert_eq!(remaining, 0);
    writer.finish().unwrap().into_inner()
}

#[test]
fn allowed_expansion_and_entry_counts_are_inclusive() {
    let max = 128 * 1024 * 1024;
    assert!(release::inspect_plugin(&make_zip(max, 6)).is_ok());
    assert!(
        release::inspect_plugin(&make_zip(max + 1, 6))
            .unwrap_err()
            .contains("解压限制")
    );
    assert!(release::inspect_plugin(&make_zip(0, 10000)).is_ok());
    assert!(
        release::inspect_plugin(&make_zip(0, 10001))
            .unwrap_err()
            .contains("10000")
    );
}

#[test]
fn damaged_bytes_and_malformed_packages_get_field_reports_without_source_execution() {
    let root = tempfile::tempdir().unwrap();
    let bytes = make_zip(0, 2);
    let expected = release::inspect_plugin(&bytes).unwrap();
    let file = root.path().join("input");
    let mut upload = Upload {
        driver: "sqlite".into(),
        path: file.clone(),
        sha256: release::sha256(&bytes),
        size: bytes.len() as i64,
    };
    assert!(inspect_upload(&expected, &upload).is_err());
    std::fs::write(&file, &bytes).unwrap();
    assert_eq!(inspect_upload(&expected, &upload).unwrap().unwrap().bytes, bytes);
    std::fs::write(&file, vec![1; bytes.len()]).unwrap();
    assert_eq!(
        inspect_upload(&expected, &upload).unwrap().unwrap_err()[0]["field"],
        "sha256"
    );
    upload.sha256 = release::sha256(&vec![1; bytes.len()]);
    assert_eq!(
        inspect_upload(&expected, &upload).unwrap().unwrap_err()[0]["field"],
        "package"
    );
}

#[test]
fn candidate_never_fills_missing_drivers_from_the_previous_snapshot() {
    let verified = release::verify(std::env::var("PEAR_MARKET_ARCHIVE").unwrap()).unwrap();
    let catalog = std::str::from_utf8(verified.catalog_bytes()).unwrap();
    let uploads = vec![Upload {
        driver: "sqlite".into(),
        size: 1024,
        path: PathBuf::new(),
        sha256: release::sha256(b"zip"),
    }];
    let plugin = release::inspect_plugin(&make_zip(0, 2)).unwrap();
    let bytes = candidate(catalog, plugin, &uploads).unwrap();
    let result = release::validate_catalog(&bytes).unwrap();
    let item = result.plugins.last().unwrap();
    assert_eq!(item.id, "fruit");
    assert_eq!(item.downloads.len(), 1);
    let mut updated = item.clone();
    updated.id = "log".into();
    updated.downloads.clear();
    assert!(candidate(catalog, updated, &uploads).unwrap_err().contains("log"));
}
