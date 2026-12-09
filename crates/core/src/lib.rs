//! Skill Cabinet core: everything that does not depend on a window.
//!
//! The UI is a thin shell over these modules. Keeping the engine here means the
//! install path, the packaging rules and the GitHub client are testable without
//! launching a desktop app.

pub mod archive;
pub mod catalog;
pub mod frontmatter;
pub mod github;
pub mod installer;
pub mod paths;
pub mod scanner;
pub mod state;

pub use github::GitHub;
pub use installer::Installer;
pub use scanner::Scanner;
pub use state::State;

/// Every user-facing failure is one of these, so the UI can show a sentence
/// instead of a Rust backtrace.
#[derive(Debug)]
pub enum SkillError {
    AlreadyInstalled(String),
    NotFound(String),
    RateLimited { reset_in_minutes: u64, authenticated: bool },
    Network(String),
    Unsafe(String),
    InvalidInput(String),
    Io(String),
    GitHub(String),
}

impl std::fmt::Display for SkillError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SkillError::AlreadyInstalled(name) => write!(
                f,
                "{name} is already installed. Replace it, or pick a different skill."
            ),
            SkillError::NotFound(what) => write!(f, "{what}"),
            SkillError::RateLimited {
                reset_in_minutes,
                authenticated,
            } => {
                if *authenticated {
                    write!(
                        f,
                        "GitHub rate limit reached. Try again in about {reset_in_minutes} minutes."
                    )
                } else {
                    write!(
                        f,
                        "GitHub allows 60 lookups an hour without an account. Add a token in Settings, or try again in about {reset_in_minutes} minutes."
                    )
                }
            }
            SkillError::Network(msg) => write!(f, "{msg}"),
            SkillError::Unsafe(msg) => write!(f, "Refusing to continue: {msg}"),
            SkillError::InvalidInput(msg) => write!(f, "{msg}"),
            SkillError::Io(msg) => write!(f, "{msg}"),
            SkillError::GitHub(msg) => write!(f, "GitHub: {msg}"),
        }
    }
}

impl std::error::Error for SkillError {}

impl SkillError {
    /// Stable code the UI switches on, e.g. to offer "Replace?" on EXISTS.
    pub fn code(&self) -> &'static str {
        match self {
            SkillError::AlreadyInstalled(_) => "EXISTS",
            SkillError::NotFound(_) => "NOT_FOUND",
            SkillError::RateLimited { .. } => "RATE_LIMITED",
            SkillError::Network(_) => "NETWORK",
            SkillError::Unsafe(_) => "UNSAFE_PATH",
            SkillError::InvalidInput(_) => "INVALID_INPUT",
            SkillError::Io(_) => "IO",
            SkillError::GitHub(_) => "GITHUB",
        }
    }
}

pub type Result<T> = std::result::Result<T, SkillError>;

impl From<std::io::Error> for SkillError {
    fn from(value: std::io::Error) -> Self {
        SkillError::Io(value.to_string())
    }
}

impl From<serde_json::Error> for SkillError {
    fn from(value: serde_json::Error) -> Self {
        SkillError::Io(value.to_string())
    }
}

impl From<reqwest::Error> for SkillError {
    fn from(value: reqwest::Error) -> Self {
        if value.is_timeout() {
            SkillError::Network("GitHub took too long to respond. Check your connection and try again.".into())
        } else if value.is_connect() {
            SkillError::Network("Could not reach GitHub. Check your connection and try again.".into())
        } else {
            SkillError::Network(value.to_string())
        }
    }
}
