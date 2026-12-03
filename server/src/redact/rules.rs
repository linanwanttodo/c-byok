//! 敏感信息识别规则与占位符生成。

use std::sync::OnceLock;

use regex::Regex;
use sha2::{Digest, Sha256};

use super::remember;

/// `{{KIND_xxxxxxxx}}`：类别 + 8 位十六进制指纹，同一值稳定。
pub fn placeholder(kind: &str, value: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(kind.as_bytes());
    hasher.update(b"\0");
    hasher.update(value.as_bytes());
    let digest = hasher.finalize();
    format!("{{{{{kind}_{}}}}}", hex::encode(&digest[..4]))
}

struct Rule {
    kind: &'static str,
    regex: Regex,
    /// 0 表示整个匹配；1+ 表示只替换该捕获组。
    group: usize,
    accept: fn(&str) -> bool,
}

fn any(_: &str) -> bool {
    true
}

fn is_real_email(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if lower.contains("example.")
        || lower.ends_with("@localhost")
        || lower.starts_with("noreply@")
        || lower.starts_with("no-reply@")
        || lower.contains("@2x")
    {
        return false;
    }
    const FILE_EXTENSIONS: [&str; 15] = [
        "png", "jpg", "jpeg", "gif", "svg", "webp", "json", "md", "ts", "tsx", "js", "rs", "css",
        "scss", "html",
    ];
    match lower.rsplit_once('.') {
        Some((_, extension)) => !FILE_EXTENSIONS.contains(&extension),
        None => false,
    }
}

fn is_secret_value(value: &str) -> bool {
    let value = value.trim_matches(['"', '\'']);
    if value.len() < 8 || value.contains("://") {
        return false;
    }
    if value.starts_with("{{") || value.starts_with("${") || value.starts_with('<') {
        return false;
    }
    !value.chars().all(|ch| matches!(ch, '*' | 'x' | 'X'))
}

fn rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        vec![
            Rule {
                kind: "PRIVATE_KEY",
                regex: Regex::new(
                    r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z0-9 ]*PRIVATE KEY-----",
                )
                .expect("private key regex"),
                group: 0,
                accept: any,
            },
            Rule {
                kind: "TOKEN",
                regex: Regex::new(r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b")
                    .expect("jwt regex"),
                group: 0,
                accept: any,
            },
            Rule {
                kind: "API_KEY",
                regex: Regex::new(
                    r"\b(?:sk|rk)-(?:ant-|proj-)?[A-Za-z0-9_-]{16,}\b|\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{20,}\b|\bgithub_pat_[A-Za-z0-9_]{20,}\b|\bglpat-[A-Za-z0-9_-]{16,}\b|\b(?:AKIA|ASIA)[0-9A-Z]{16}\b|\bAIza[0-9A-Za-z_-]{30,}\b|\bxox[abposr]-[A-Za-z0-9-]{10,}\b|\bhf_[A-Za-z0-9]{30,}\b|\bgsk_[A-Za-z0-9]{20,}\b|\bxai-[A-Za-z0-9]{20,}\b|\bnpm_[A-Za-z0-9]{30,}\b|\bpypi-[A-Za-z0-9_-]{30,}\b|\b(?:sk|rk)_live_[A-Za-z0-9]{16,}\b",
                )
                .expect("api key regex"),
                group: 0,
                accept: any,
            },
            Rule {
                kind: "TOKEN",
                regex: Regex::new(r"(?i)\bbearer\s+([A-Za-z0-9._~+/-]{16,}=*)").expect("bearer regex"),
                group: 1,
                accept: any,
            },
            Rule {
                kind: "PASSWORD",
                regex: Regex::new(r"(://[^:/@\s]{1,64}:)([^@/\s]{3,64})(@)")
                    .expect("url password regex"),
                group: 2,
                accept: any,
            },
            Rule {
                kind: "SECRET",
                regex: Regex::new(
                    r#"(?:(?i:\b(?:password|passwd|passphrase|secret|token|api[_-]?key|access[_-]?key|private[_-]?key|credential)\b)|密码|口令|密钥|令牌)\s*[:=：]\s*["']?([^\s"',;，。]{8,})"#,
                )
                .expect("secret regex"),
                group: 1,
                accept: is_secret_value,
            },
            Rule {
                kind: "PHONE",
                regex: Regex::new(r"\b1[3-9]\d{9}\b|\+?86[- ]?1[3-9]\d{9}").expect("phone regex"),
                group: 0,
                accept: any,
            },
            Rule {
                kind: "EMAIL",
                regex: Regex::new(r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b")
                    .expect("email regex"),
                group: 0,
                accept: is_real_email,
            },
        ]
    })
}

impl Rule {
    fn apply(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        for captures in self.regex.captures_iter(text) {
            let Some(matched) = captures.get(self.group) else {
                continue;
            };
            if matched.start() < last || !(self.accept)(matched.as_str()) {
                continue;
            }
            out.push_str(&text[last..matched.start()]);
            out.push_str(&remember(self.kind, matched.as_str()));
            last = matched.end();
        }
        out.push_str(&text[last..]);
        out
    }
}

pub fn mask_text(text: &str) -> String {
    let mut current = text.to_string();
    for rule in rules() {
        if current.is_empty() {
            break;
        }
        current = rule.apply(&current);
    }
    current
}

#[cfg(test)]
mod tests {
    use super::*;

    fn masked(text: &str, kind: &str) -> bool {
        let output = mask_text(text);
        output != text && output.contains(&format!("{{{{{kind}_"))
    }

    #[test]
    fn placeholders_are_stable_and_kind_scoped() {
        let first = placeholder("API_KEY", "sk-abcdefghijklmnopqrstuvwxyz");
        let second = placeholder("API_KEY", "sk-abcdefghijklmnopqrstuvwxyz");
        assert_eq!(first, second);
        assert_ne!(
            first,
            placeholder("SECRET", "sk-abcdefghijklmnopqrstuvwxyz")
        );
        assert!(first.starts_with("{{API_KEY_") && first.ends_with("}}"));
    }

    #[test]
    fn masks_phone_email_and_keys() {
        assert!(masked("我的手机号是 13800138000", "PHONE"));
        assert!(masked("联系 zhang.san@company.cn 处理", "EMAIL"));
        assert!(masked("api_key: abcdef1234567890", "SECRET"));
        assert!(masked("password: hunter2hunter2", "SECRET"));
        assert!(masked(
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U",
            "TOKEN"
        ));
        assert!(masked(
            "postgres://admin:s3cr3tpass@db.local/app",
            "PASSWORD"
        ));
    }

    #[test]
    fn keeps_placeholders_and_benign_text() {
        let text = "password: {{SECRET_ab12cd34}}";
        assert_eq!(mask_text(text), text);
        assert_eq!(mask_text("联系 user@example.com"), "联系 user@example.com");
        assert_eq!(mask_text("版本 1.2.3 已发布"), "版本 1.2.3 已发布");
        assert_eq!(mask_text("icon@2x.png"), "icon@2x.png");
    }

    #[test]
    fn masks_private_key_blocks() {
        let text = "-----BEGIN RSA PRIVATE KEY-----\nMIIEow\n-----END RSA PRIVATE KEY-----";
        assert!(masked(text, "PRIVATE_KEY"));
    }
}
