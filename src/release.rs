use std::{collections::BTreeMap, path::Path};

pub struct VerifiedRelease {
    catalog_bytes: Vec<u8>,
    packages: BTreeMap<String, Vec<u8>>,
}

impl VerifiedRelease {
    pub fn catalog_bytes(&self) -> &[u8] {
        &self.catalog_bytes
    }
    pub fn packages(&self) -> &BTreeMap<String, Vec<u8>> {
        &self.packages
    }
}

pub fn verify(_file: impl AsRef<Path>) -> Result<VerifiedRelease, String> {
    Err("尚未核验归档".to_owned())
}
