//! SGP.22 section 4.1 Activation Code parsing.
//!
//! Format: `LPA:1$SM-DP+ hostname$matching ID[$OID][$confirmation code flag]`.
//! A plain code without the `LPA:` prefix is accepted as well (lpac convention).

use serde::{Deserialize, Serialize};

use crate::error::EsimError;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivationCode {
    pub format: u8,
    pub hostname: String,
    pub token: String,
    pub oid: Option<String>,
    pub cc_required: bool,
}

impl ActivationCode {
    pub fn parse(input: &str) -> Result<Self, EsimError> {
        let text = input.trim();
        let text = text
            .strip_prefix("LPA:")
            .or_else(|| text.strip_prefix("lpa:"))
            .unwrap_or(text);
        let fields: Vec<&str> = text.split('$').collect();
        if fields.len() < 3 {
            return Err(EsimError::ActivationCode(
                "expected at least 3 $-separated fields".into(),
            ));
        }
        let format = fields[0]
            .parse::<u8>()
            .map_err(|_| EsimError::ActivationCode(format!("bad format '{}'", fields[0])))?;
        if format != 1 {
            return Err(EsimError::ActivationCode(format!(
                "unsupported AC_Format {format}"
            )));
        }
        let hostname = fields[1].trim().to_owned();
        let token = fields[2].trim().to_owned();
        if hostname.is_empty() || token.is_empty() {
            return Err(EsimError::ActivationCode(
                "hostname and matching ID must not be empty".into(),
            ));
        }
        if hostname.contains('$') || token.contains('$') {
            return Err(EsimError::ActivationCode(
                "'$' is not permitted in hostname or matching ID".into(),
            ));
        }
        let oid = fields
            .get(3)
            .filter(|value| !value.is_empty())
            .map(|v| (*v).to_owned());
        let cc_required = fields.get(4).is_some_and(|value| *value == "1");
        Ok(Self {
            format,
            hostname,
            token,
            oid,
            cc_required,
        })
    }

    /// Encode back to the SGP.22 string representation.
    pub fn to_code(&self) -> String {
        let mut out = format!("{}${}${}", self.format, self.hostname, self.token);
        if let Some(oid) = &self.oid {
            out.push('$');
            out.push_str(oid);
        } else if self.cc_required {
            out.push('$');
        }
        if self.cc_required && self.oid.is_some() {
            out.push_str("$1");
        }
        out
    }

    pub fn to_qr(&self) -> String {
        format!("LPA:{}", self.to_code())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_redtea_code() {
        let code =
            ActivationCode::parse("LPA:1$rsp.esim.pub$00000000000000000000000000000000").unwrap();
        assert_eq!(code.hostname, "rsp.esim.pub");
        assert_eq!(code.token, "00000000000000000000000000000000");
        assert!(!code.cc_required);
        assert_eq!(
            code.to_qr(),
            "LPA:1$rsp.esim.pub$00000000000000000000000000000000"
        );
    }

    #[test]
    fn parses_optional_fields() {
        let code = ActivationCode::parse("1$smdp.example.com$ABC$1.2.3$1").unwrap();
        assert_eq!(code.oid.as_deref(), Some("1.2.3"));
        assert!(code.cc_required);
        assert_eq!(code.to_code(), "1$smdp.example.com$ABC$1.2.3$1");
    }

    #[test]
    fn rejects_bad_format() {
        assert!(ActivationCode::parse("LPA:2$host$token").is_err());
        assert!(ActivationCode::parse("LPA:1$host").is_err());
    }
}
