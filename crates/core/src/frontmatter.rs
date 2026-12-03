use serde::{Deserialize, Serialize};

/// What a SKILL.md says about itself. Claude Code reads `name` and
/// `description` first, so those get first-class fields; the rest is shown in
/// the UI when present.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct SkillMeta {
    pub name: String,
    pub description: String,
    pub version: String,
    #[serde(rename = "argumentHint")]
    pub argument_hint: String,
    pub license: String,
    pub tools: Vec<String>,
    #[serde(rename = "hasFrontmatter")]
    pub has_frontmatter: bool,
    pub summary: String,
}

#[derive(Debug, Deserialize)]
struct RawFront {
    name: Option<serde_yaml::Value>,
    description: Option<serde_yaml::Value>,
    version: Option<serde_yaml::Value>,
    license: Option<serde_yaml::Value>,
    metadata: Option<serde_yaml::Value>,
    #[serde(rename = "argument-hint")]
    argument_hint: Option<serde_yaml::Value>,
    #[serde(rename = "allowed-tools")]
    allowed_tools: Option<serde_yaml::Value>,
    #[serde(rename = "allowed_tools")]
    allowed_tools_alt: Option<serde_yaml::Value>,
}

/// Split a SKILL.md into its YAML frontmatter and the markdown body.
pub fn split(text: &str) -> (Option<&str>, &str) {
    let clean = text.strip_prefix('\u{feff}').unwrap_or(text);
    if !clean.starts_with("---") {
        return (None, clean);
    }
    let after_first = match clean.find('\n') {
        Some(i) => &clean[i + 1..],
        None => return (None, clean),
    };
    // Find a closing fence that is exactly `---` on its own line.
    let mut offset = 0usize;
    for line in after_first.split_inclusive('\n') {
        if line.trim_end_matches(['\r', '\n']).trim() == "---" {
            let front = &after_first[..offset];
            let body = &after_first[offset + line.len()..];
            return (Some(front), body);
        }
        offset += line.len();
    }
    (None, clean)
}

/// Read name/description/version out of a SKILL.md, falling back to the folder
/// name and first paragraph so every installed skill has something to show.
pub fn read_metadata(markdown: &str, folder: &str) -> SkillMeta {
    let (front, body) = split(markdown);
    let mut meta = SkillMeta {
        name: folder.to_string(),
        has_frontmatter: front.is_some(),
        summary: first_paragraph(body),
        ..Default::default()
    };

    if let Some(front) = front {
        if let Ok(raw) = serde_yaml::from_str::<RawFront>(front) {
            if let Some(name) = as_string(raw.name) {
                if !name.is_empty() {
                    meta.name = name;
                }
            }
            if let Some(desc) = as_string(raw.description) {
                meta.description = desc;
            }
            let mut version = as_string(raw.version).unwrap_or_default();
            if version.is_empty() {
                if let Some(serde_yaml::Value::Mapping(map)) = raw.metadata {
                    version = map
                        .get(serde_yaml::Value::String("version".into()))
                        .and_then(|v| as_string(Some(v.clone())))
                        .unwrap_or_default();
                }
            }
            meta.version = version;
            meta.license = as_string(raw.license).unwrap_or_default();
            meta.argument_hint = as_string(raw.argument_hint).unwrap_or_default();
            let tools = raw.allowed_tools.or(raw.allowed_tools_alt);
            meta.tools = match tools {
                Some(serde_yaml::Value::Sequence(seq)) => seq
                    .into_iter()
                    .filter_map(|v| as_string(Some(v)))
                    .collect::<Vec<_>>(),
                Some(other) => as_string(Some(other))
                    .map(|s| {
                        s.split(|c: char| c == ',' || c.is_whitespace())
                            .filter(|p| !p.is_empty())
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
                None => Vec::new(),
            };
        }
    }

    if meta.description.is_empty() {
        meta.description = first_paragraph(body);
    }
    meta
}

fn as_string(value: Option<serde_yaml::Value>) -> Option<String> {
    match value? {
        serde_yaml::Value::String(s) => Some(s.trim().to_string()),
        serde_yaml::Value::Number(n) => Some(n.to_string()),
        serde_yaml::Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// First prose paragraph of the body, used as a fallback description.
pub fn first_paragraph(body: &str) -> String {
    let joined = body
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("<!--"))
        .collect::<Vec<_>>()
        .join(" ");
    let cleaned = joined.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&cleaned, 260)
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    format!("{}…", cut.trim_end())
}

/// Frontmatter for a skill written inside the app, safely quoted.
pub fn build_frontmatter(name: &str, description: &str, version: Option<&str>) -> String {
    let q = |s: &str| {
        format!(
            "\"{}\"",
            s.replace('\\', "\\\\")
                .replace('"', "\\\"")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        )
    };
    let mut out = String::from("---\n");
    out.push_str(&format!("name: {}\n", q(name)));
    out.push_str(&format!("description: {}\n", q(description)));
    if let Some(v) = version.filter(|v| !v.is_empty()) {
        out.push_str(&format!("version: {}\n", q(v)));
    }
    out.push_str("---\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_quoted_and_nested_values() {
        let md = "---\nname: hallmark\ndescription: \"Design skill for websites. Never on existing designs.\"\nversion: 2.0.0\nmetadata:\n  version: 9.9.9\nargument-hint: \"<prompt> | redesign <path>\"\n---\n\n# Hallmark\n\nBody.\n";
        let meta = read_metadata(md, "folder");
        assert_eq!(meta.name, "hallmark");
        assert!(meta.description.starts_with("Design skill"));
        assert_eq!(meta.version, "2.0.0");
        assert_eq!(meta.argument_hint, "<prompt> | redesign <path>");
        assert!(meta.has_frontmatter);
    }

    #[test]
    fn falls_back_to_folder_and_paragraph() {
        let meta = read_metadata("# Title\n\nSome description here.\n", "my-folder");
        assert_eq!(meta.name, "my-folder");
        assert_eq!(meta.description, "Some description here.");
        assert!(!meta.has_frontmatter);
    }

    #[test]
    fn folded_and_literal_blocks() {
        let md = "---\nname: x\ndescription: >\n  Folded text that\n  spans lines\nmetadata:\n  version: 1.2.3\n---\nbody";
        let meta = read_metadata(md, "x");
        assert_eq!(meta.description, "Folded text that spans lines");
        assert_eq!(meta.version, "1.2.3");
    }

    #[test]
    fn version_from_metadata_when_top_level_missing() {
        let md = "---\nname: a\ndescription: b\nmetadata:\n  version: 4.5.6\n---\n";
        assert_eq!(read_metadata(md, "a").version, "4.5.6");
    }

    #[test]
    fn no_closing_fence_is_not_frontmatter() {
        let md = "---\nname: a\n\n# Body\n";
        let meta = read_metadata(md, "folder");
        assert!(!meta.has_frontmatter);
        assert_eq!(meta.name, "folder");
    }

    #[test]
    fn build_escapes_quotes_and_newlines() {
        let out = build_frontmatter("a", "say \"hi\"\nthere", None);
        assert!(out.contains("description: \"say \\\"hi\\\" there\""));
        assert_eq!(out.split('\n').filter(|l| l.starts_with("description")).count(), 1);
    }

    #[test]
    fn truncates_long_descriptions_on_char_boundaries() {
        let body = "é".repeat(400);
        let meta = read_metadata(&body, "x");
        assert!(meta.description.chars().count() <= 261);
    }
}
