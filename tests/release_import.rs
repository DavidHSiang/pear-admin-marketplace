use app::release;
use sha2::{Digest, Sha256};
use std::{env, fs, path::PathBuf};

fn official_archive() -> PathBuf {
    env::var_os("PEAR_MARKET_ARCHIVE")
        .expect("请设置 PEAR_MARKET_ARCHIVE")
        .into()
}

#[laravel::test]
fn official_archive_yields_original_catalog_and_every_package() {
    let verified = release::verify(official_archive()).expect("正式归档应通过");
    assert_eq!(verified.catalog_bytes().len(), 9298);
    assert_eq!(
        hex::encode(Sha256::digest(verified.catalog_bytes())),
        "8f78a0d9ec135faf2f4cb2e916586f74baacabc1c2392cb55026641f1b162979"
    );
    assert_eq!(verified.packages().len(), 31);
    let catalog: serde_json::Value = serde_json::from_slice(verified.catalog_bytes()).unwrap();
    let plugins = catalog["plugins"].as_array().unwrap();
    assert_eq!(plugins.len(), 10);
    for entry in plugins
        .iter()
        .flat_map(|plugin| ["postgres", "mysql", "sqlite"].map(|driver| &plugin["downloads"][driver]))
        .chain([&catalog["connector"]])
    {
        let path = entry["file"].as_str().unwrap();
        let bytes = &verified.packages()[path];
        assert_eq!(entry["size"], bytes.len());
        assert_eq!(entry["sha256"], hex::encode(Sha256::digest(bytes)));
    }
}

#[laravel::test]
fn a_changed_zip_signature_fails_before_parsing() {
    let mut bytes = fs::read(official_archive()).unwrap();
    bytes[0] ^= 1;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("changed.zip");
    fs::write(&file, bytes).unwrap();
    let error = release::verify(file).err().expect("篡改后必须拒绝");
    assert!(error.contains("归档 SHA-256"), "{error}");
}
