use serde::{Deserialize, Serialize};
use std::fmt;

macro_rules! id_newtype {
    ($name:ident, $label:literal) => {
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn new(raw: impl Into<String>) -> Result<Self, crate::error::DomainError> {
                let raw = raw.into();
                if raw.is_empty() || raw.len() > 64 || !raw.chars().all(|c| c.is_ascii_graphic()) {
                    return Err(crate::error::DomainError::Invalid(format!(
                        "{} id must be 1..=64 printable ascii chars",
                        $label
                    )));
                }
                Ok(Self(raw))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }

            pub fn into_inner(self) -> String {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

id_newtype!(ItemId, "item");
id_newtype!(FileId, "file");
id_newtype!(SourceId, "source");
id_newtype!(SessionId, "session");
id_newtype!(JobId, "job");
id_newtype!(RequestId, "request");
id_newtype!(ScanId, "scan");
id_newtype!(OutboxId, "outbox");
id_newtype!(CorrelationId, "correlation");
