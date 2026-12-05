//! YAML parsing for Compose files without an unsafe libyaml dependency.

use saphyr::{MappingOwned, ScalarOwned, ScalarStyle, YamlLoader, YamlOwned};
use saphyr_parser::Parser;

/// Inspect a mapping through Compose replacement tags.
pub(super) fn as_mapping(value: &YamlOwned) -> Option<&MappingOwned> {
    untag(value).as_mapping()
}

/// Inspect a sequence through Compose replacement tags.
pub(super) fn as_sequence(value: &YamlOwned) -> Option<&Vec<YamlOwned>> {
    untag(value).as_sequence()
}

/// Retain tags in the document while allowing callers to inspect their contents.
fn untag(mut value: &YamlOwned) -> &YamlOwned {
    while let YamlOwned::Tagged(_, inner) = value {
        value = inner;
    }
    value
}

/// Parse exactly one YAML document, treating an empty file as null.
pub(super) fn from_str(input: &str) -> Result<YamlOwned, String> {
    let mut loader = YamlLoader::<YamlOwned>::default();
    loader.early_parse(false);
    Parser::new_from_str(input)
        .load(&mut loader, true)
        .map_err(|error| error.to_string())?;
    if let Some(error) = loader.error() {
        return Err(error.to_string());
    }
    let mut documents = loader.into_documents();
    match documents.len() {
        0 => Ok(YamlOwned::Value(ScalarOwned::Null)),
        1 => {
            let mut document = documents.remove(0);
            resolve_merges(&mut document)?;
            Ok(document)
        }
        _ => Err("Compose configuration must contain a single YAML document".to_string()),
    }
}

/// Expand Compose merge mappings without overriding explicit values.
fn resolve_merges(value: &mut YamlOwned) -> Result<(), String> {
    match value {
        YamlOwned::Mapping(mapping) => {
            let mut explicit = MappingOwned::new();
            let mut merge = None;
            for (mut key, mut child) in std::mem::take(mapping) {
                let is_merge = match &key {
                    YamlOwned::Representation(text, style, tag) if text == "<<" => {
                        (*style == ScalarStyle::Plain && tag.is_none())
                            || tag.as_ref().is_some_and(|tag| {
                                tag.handle == "tag:yaml.org,2002:" && tag.suffix == "merge"
                            })
                    }
                    _ => false,
                };
                resolve_merges(&mut child)?;
                if is_merge {
                    if merge.replace(child).is_some() {
                        return Err("Duplicate Compose YAML merge key".to_string());
                    }
                } else {
                    resolve_merges(&mut key)?;
                    if explicit.insert(key, child).is_some() {
                        return Err("Duplicate Compose YAML mapping key".to_string());
                    }
                }
            }
            let mut merged = MappingOwned::new();
            if let Some(source) = merge {
                let sources = match source {
                    YamlOwned::Sequence(sources) => sources,
                    source => vec![source],
                };
                for source in sources {
                    let source = as_mapping(&source)
                        .ok_or_else(|| "Compose YAML merge source must be a mapping".to_string())?;
                    for (key, value) in source {
                        if !merged.contains_key(key) {
                            merged.insert(key.clone(), value.clone());
                        }
                    }
                }
            }
            for (key, value) in explicit {
                merged.insert(key, value);
            }
            *mapping = merged;
        }
        YamlOwned::Sequence(values) => {
            for value in values {
                resolve_merges(value)?;
            }
        }
        YamlOwned::Tagged(_, value) => resolve_merges(value)?,
        YamlOwned::Representation(..) => value
            .parse_representation()
            .then_some(())
            .ok_or_else(|| "Invalid Compose YAML scalar".to_string())?,
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{as_mapping, as_sequence, from_str};

    /// Match the previous parser's tag-transparent collection accessors.
    #[test]
    fn collection_accessors_inspect_tagged_values() {
        let mapping = from_str("!override {image: alpine}").expect("tagged mapping");
        assert!(as_mapping(&mapping).is_some());
        assert!(as_sequence(&mapping).is_none());
        let sequence = from_str("!override [debug]").expect("tagged sequence");
        assert!(as_mapping(&sequence).is_none());
        assert_eq!(as_sequence(&sequence).expect("sequence").len(), 1);
    }

    /// Keep null documents and invalid input handling consistent with Compose parsing.
    #[test]
    fn accepts_empty_documents_and_rejects_invalid_or_multiple_documents() {
        assert!(from_str("").expect("empty document").is_null());
        assert!(from_str("# comment\n").expect("comment only").is_null());
        assert!(from_str("null").expect("null document").is_null());
        assert!(from_str("services: [").is_err());
        assert!(from_str("---\nservices: {}\n---\nservices: {}").is_err());
        assert!(from_str("services: {}\nservices: {}").is_err());
    }

    /// Resolve Compose merge keys with explicit fields and earlier sources taking precedence.
    #[test]
    fn resolves_compose_merge_keys() {
        let document = from_str("x-first: &first {name: devcontainer, image: alpine}\nx-second: &second {name: other, user: '1000'}\n<<: [*first, *second]\nservices: {app: {<<: *first, image: debian}}\n").unwrap();
        assert_eq!(
            document.as_mapping_get("name").and_then(|v| v.as_str()),
            Some("devcontainer")
        );
        assert_eq!(
            document.as_mapping_get("user").and_then(|v| v.as_str()),
            Some("1000")
        );
        assert_eq!(
            document
                .as_mapping_get("services")
                .unwrap()
                .as_mapping_get("app")
                .unwrap()
                .as_mapping_get("image")
                .and_then(|v| v.as_str()),
            Some("debian")
        );
        assert!(document.as_mapping_get("<<").is_none());
    }

    /// Reject merge sources that cannot supply mapping entries.
    #[test]
    fn rejects_invalid_merge_sources() {
        assert!(from_str("<<: false").is_err());
        assert!(from_str("value: !!int invalid").is_err());
        assert!(from_str("<<: {}\n!!merge <<: {}").is_err());
        let explicit = from_str("x: &x {image: alpine}\n!!merge <<: *x").unwrap();
        assert_eq!(
            explicit.as_mapping_get("image").and_then(|v| v.as_str()),
            Some("alpine")
        );
        assert!(from_str("<<: [valid, invalid]").is_err());
    }

    /// Quoted merge-like keys remain ordinary mapping keys.
    #[test]
    fn preserves_literal_merge_keys() {
        for input in ["x-data: {\"<<\": literal}", "x-data: { !!str <<: literal }"] {
            let document = from_str(input).unwrap();
            assert_eq!(
                document
                    .as_mapping_get("x-data")
                    .unwrap()
                    .as_mapping_get("<<")
                    .and_then(|v| v.as_str()),
                Some("literal")
            );
        }
        assert!(from_str("foo: 1\n'foo': 2").is_err());
    }

    /// Re-normalization retains already resolved scalars and literal keys.
    #[test]
    fn merge_resolution_is_idempotent() {
        let mut document =
            from_str("x: &x {image: alpine}\nservices: {app: {<<: *x}}\nliteral: {'<<': value}")
                .unwrap();
        let expected = document.clone();
        super::resolve_merges(&mut document).unwrap();
        assert_eq!(document, expected);
    }

    /// Resolve anchors without changing quoted scalars or Compose extension tags.
    #[test]
    fn preserves_aliases_scalars_and_compose_tags() {
        let document = from_str(
            "defaults: &defaults {image: 'alpine:3.20', user: '1000'}\nservices:\n  app: *defaults\n  debug: {profiles: !reset []}\nquoted: 'true'\nboolean: true\n",
        )
        .expect("Compose aliases and tags");
        let app = document
            .as_mapping_get("services")
            .and_then(|services| services.as_mapping_get("app"))
            .expect("aliased service");
        assert_eq!(
            app.as_mapping_get("image").and_then(|value| value.as_str()),
            Some("alpine:3.20")
        );
        assert_eq!(
            app.as_mapping_get("user").and_then(|value| value.as_str()),
            Some("1000")
        );
        assert_eq!(
            document
                .as_mapping_get("quoted")
                .and_then(|value| value.as_str()),
            Some("true")
        );
        assert_eq!(
            document
                .as_mapping_get("boolean")
                .and_then(|value| value.as_bool()),
            Some(true)
        );
    }
}
