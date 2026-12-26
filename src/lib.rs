mod args;
pub mod handler;
mod tools;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bus {
    Session,
    System,
}

impl Bus {
    pub fn from_name(value: &str) -> Result<Self, String> {
        match value {
            "session" => Ok(Self::Session),
            "system" => Ok(Self::System),
            other => Err(format!(
                "Unsupported bus '{}': expected 'session' or 'system'",
                other
            )),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::System => "system",
        }
    }
}
