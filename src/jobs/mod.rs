use crate::release::Plugin;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_compares_all_frozen_manifest_fields_and_never_exposes_sources() {
        let mut actual = Plugin {
            id: "orchard".into(),
            name: "果园".into(),
            version: "0.1.0".into(),
            category: "example".into(),
            description: String::new(),
            default_enabled: false,
            required: vec!["dict".into(), "mail".into()],
            optional: vec![],
            downloads: Default::default(),
        };
        let mut expected = actual.clone();
        assert!(manifest_issues(&expected, &actual).is_empty());
        expected.name = "私人草稿".into();
        actual.required.reverse();
        expected.version = "0.2.0".into();
        let issues = manifest_issues(&expected, &actual);
        assert_eq!(
            issues.iter().map(|i| i["field"].as_str().unwrap()).collect::<Vec<_>>(),
            ["name", "version", "required"]
        );
        assert!(!serde_json::to_string(&issues).unwrap().contains("私人草稿"));
    }
}
