use serde::{Deserialize, Serialize};

/// A curated starter shelf so the app is useful before the user has searched
/// for anything. These are real public repositories.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CuratedRepo {
    pub repo: String,
    pub title: String,
    pub blurb: String,
    pub tags: Vec<String>,
    #[serde(default)]
    pub is_marketplace: bool,
}

/// A skill template the Write view uses to pre-fill the editor.
pub const STARTER: &str = r#"---
name: {{slug}}
description: "Say what this skill does and when to use it, in one or two sentences. This line is how Claude decides to load the skill."
---

# {{name}}

## When to use it

Use this when the user asks for {{topic}}.

## Steps

1. Start by checking what is already in the project.
2. Do the work.
3. Confirm the result before finishing.
"#;

pub fn curated() -> Vec<CuratedRepo> {
    vec![
        CuratedRepo {
            repo: "anthropics/skills".into(),
            title: "Anthropic skills".into(),
            blurb: "The reference collection: docx, pdf, pptx, xlsx, frontend design, skill creator, MCP builder.".into(),
            tags: vec!["official".into(), "documents".into(), "design".into()],
            is_marketplace: false,
        },
        CuratedRepo {
            repo: "ComposioHQ/awesome-claude-skills".into(),
            title: "Awesome Claude Skills".into(),
            blurb: "Large community index with hundreds of skills and app automations.".into(),
            tags: vec!["community".into(), "index".into(), "automation".into()],
            is_marketplace: false,
        },
        CuratedRepo {
            repo: "coreyhaines31/marketingskills".into(),
            title: "Marketing skills".into(),
            blurb: "CRO, copywriting, SEO, analytics, ads and attribution playbooks.".into(),
            tags: vec!["marketing".into(), "growth".into()],
            is_marketplace: false,
        },
        CuratedRepo {
            repo: "obra/superpowers-marketplace".into(),
            title: "Superpowers".into(),
            blurb: "A plugin marketplace repo. Browse the manifest, then install the skills repos it points to.".into(),
            tags: vec!["marketplace".into(), "workflow".into()],
            is_marketplace: true,
        },
        CuratedRepo {
            repo: "Nutlope/hallmark".into(),
            title: "Hallmark".into(),
            blurb: "Anti-slop design skill: token discipline and a hard floor against generated-looking UI.".into(),
            tags: vec!["design".into(), "single-skill".into()],
            is_marketplace: false,
        },
        CuratedRepo {
            repo: "sickn33/agentic-awesome-skills".into(),
            title: "Agentic awesome skills".into(),
            blurb: "Thousands of skills packaged as plugins. Filter by path once scanned.".into(),
            tags: vec!["community".into(), "large".into()],
            is_marketplace: false,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curated_is_non_empty() {
        let c = curated();
        assert!(!c.is_empty());
        for r in c {
            assert!(!r.repo.is_empty());
            assert!(!r.title.is_empty());
        }
    }
}
