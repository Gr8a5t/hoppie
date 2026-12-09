use std::{env, fs, io, time::Duration};

use reqwest::{Client, ClientBuilder, header::HeaderValue, redirect::Policy};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyError {
    Missing,
    Invalid,
    EnvFileUnreadable,
}

pub(super) fn client_builder(
    connect_timeout: Duration,
    request_timeout: Duration,
) -> ClientBuilder {
    Client::builder()
        .redirect(Policy::none())
        .connect_timeout(connect_timeout)
        .timeout(request_timeout)
}

pub(super) fn authorization(key_name: &str) -> Result<HeaderValue, KeyError> {
    match env::var(key_name) {
        Ok(key) => bearer_header(&key),
        Err(env::VarError::NotUnicode(_)) => Err(KeyError::Invalid),
        Err(env::VarError::NotPresent) => {
            let cwd = env::current_dir().map_err(|_| KeyError::EnvFileUnreadable)?;
            // Tauri dev launches the daemon from src-tauri.
            let project = if cwd.ends_with("src-tauri") {
                cwd.parent().unwrap_or(&cwd)
            } else {
                &cwd
            };
            let contents = fs::read_to_string(project.join(".env")).map_err(|error| {
                if error.kind() == io::ErrorKind::NotFound {
                    KeyError::Missing
                } else {
                    KeyError::EnvFileUnreadable
                }
            })?;
            bearer_header(dotenv_key(&contents, key_name)?)
        }
    }
}

fn dotenv_key<'a>(contents: &'a str, key_name: &str) -> Result<&'a str, KeyError> {
    for line in contents.lines() {
        let line = line.trim_start();
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        if name.trim() != key_name {
            continue;
        }
        let value = value.trim_start();
        if let Some(quote @ ('\'' | '"')) = value.chars().next() {
            let (key, rest) = value[1..].split_once(quote).ok_or(KeyError::Invalid)?;
            let rest = rest.trim_start();
            if !rest.is_empty() && !rest.starts_with('#') {
                return Err(KeyError::Invalid);
            }
            return Ok(key);
        }
        return Ok(value.split('#').next().unwrap_or_default().trim_end());
    }
    Err(KeyError::Missing)
}

fn bearer_header(key: &str) -> Result<HeaderValue, KeyError> {
    let key = key.trim();
    let key = key.strip_prefix("Bearer ").unwrap_or(key).trim();
    if key.is_empty() {
        return Err(KeyError::Missing);
    }
    if !key
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"-._~+/=".contains(&byte))
    {
        return Err(KeyError::Invalid);
    }
    let mut header =
        HeaderValue::from_str(&format!("Bearer {key}")).map_err(|_| KeyError::Invalid)?;
    header.set_sensitive(true);
    Ok(header)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_the_configured_key_from_a_dotenv_entry() {
        let contents = "# comment\nGROQ_API_KEY=other\nexport LLM_API_KEY = 'test_key' # comment\n";
        let header = bearer_header(dotenv_key(contents, "LLM_API_KEY").unwrap()).unwrap();
        assert_eq!(header, "Bearer test_key");
        assert!(header.is_sensitive());
        assert_eq!(dotenv_key(contents, "GROQ_API_KEY"), Ok("other"));
    }

    #[test]
    fn normalizes_a_copied_bearer_prefix() {
        let header = bearer_header("Bearer test_key").unwrap();
        assert_eq!(header, "Bearer test_key");
        assert!(header.is_sensitive());
    }

    #[test]
    fn rejects_missing_or_invalid_credentials() {
        assert_eq!(
            dotenv_key("# LLM_API_KEY=unused", "LLM_API_KEY"),
            Err(KeyError::Missing)
        );
        assert_eq!(
            dotenv_key("LLM_API_KEY='unclosed", "LLM_API_KEY"),
            Err(KeyError::Invalid)
        );
        assert_eq!(bearer_header(""), Err(KeyError::Missing));
        assert_eq!(
            bearer_header("test\r\nX-Injected: true"),
            Err(KeyError::Invalid)
        );
    }
}
