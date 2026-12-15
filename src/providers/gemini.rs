use super::*;

/// Gemini CLI's own OAuth client, read from its installed code (needed to renew its login).
/// Only caches a found client so installing Gemini CLI after Hoversage starts still works.
fn client() -> Option<(String, String)> {
    static CLIENT: Mutex<Option<(String, String)>> = Mutex::new(None);
    {
        let cache = CLIENT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = cache.as_ref() {
            return Some(hit.clone());
        }
    }
    let mut roots = Vec::new();
    if let Some(data) = dirs::data_dir() {
        roots.push(data.join("npm/node_modules/@google"));
    }
    if let Some(local) = dirs::data_local_dir() {
        roots.push(local.join("pnpm/global/5/node_modules/@google"));
    }
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join(".bun/install/global/node_modules/@google"));
    }
    let dirs: Vec<_> = roots
        .iter()
        .flat_map(|root| {
            [
                root.join("gemini-cli/bundle"),
                root.join("gemini-cli/node_modules/@google/gemini-cli-core/dist/src/code_assist"),
                root.join("gemini-cli-core/dist/src/code_assist"),
            ]
        })
        .collect();
    let found = dirs
        .iter()
        .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "js"))
        .find_map(|p| client_from(&std::fs::read_to_string(p).ok()?))?;
    *CLIENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(found.clone());
    Some(found)
}

fn client_from(js: &str) -> Option<(String, String)> {
    let constant = |name: &str| {
        let rest = &js[js.find(&format!("{name} = \""))? + name.len() + 4..];
        let v = &rest[..rest.find('"')?];
        (!v.is_empty() && v.len() < 200).then(|| v.to_owned())
    };
    Some((
        constant("OAUTH_CLIENT_ID")?,
        constant("OAUTH_CLIENT_SECRET")?,
    ))
}

fn current(creds: &Value, now: i64) -> Option<&str> {
    if creds["expiry_date"].as_i64()? <= now + 60_000 {
        return None;
    }
    string(&creds["access_token"])
}

/// Only "Login with Google" has a Code Assist quota; API key and Vertex AI modes do not.
fn google_login(settings: &Value) -> bool {
    let kind = &settings["security"]["auth"]["selectedType"];
    let kind = if kind.is_null() {
        &settings["selectedAuthType"]
    } else {
        kind
    };
    string(kind).is_none_or(|k| k == "oauth-personal")
}

/// Renewed access token, kept in memory only (the CLI owns and rewrites its own file).
static RENEWED: Mutex<Option<(String, String, i64)>> = Mutex::new(None);

fn renew(a: &Agent, refresh: &str, now: i64) -> Result<String> {
    {
        let cache = RENEWED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((r, token, exp)) = cache.as_ref() {
            if r == refresh && *exp > now + 60_000 {
                return Ok(token.clone());
            }
        }
    }
    let (id, secret) = client().ok_or(EXPIRED)?;
    let data = response(a.post("https://oauth2.googleapis.com/token").send_form(&[
        ("client_id", id.as_str()),
        ("client_secret", secret.as_str()),
        ("refresh_token", refresh),
        ("grant_type", "refresh_token"),
    ]))
    .map_err(|e| {
        if e == "Usage service unavailable" {
            e
        } else {
            EXPIRED
        }
    })?;
    let token = string(&data["access_token"]).ok_or(INVALID)?.to_owned();
    let ttl = data["expires_in"].as_i64().unwrap_or(0);
    *RENEWED.lock().unwrap_or_else(|e| e.into_inner()) =
        Some((refresh.to_owned(), token.clone(), now + ttl * 1000));
    Ok(token)
}

pub(super) fn fetch(a: &Agent, home: &Path, s: &mut ProviderSnapshot) -> Result<()> {
    let dir = home.join(".gemini");
    if !google_login(&read(&dir.join("settings.json")).unwrap_or_default()) {
        return Ok(());
    }
    let creds = read(&dir.join("oauth_creds.json")).unwrap_or_default();
    let now = Utc::now().timestamp_millis();
    let token = match current(&creds, now) {
        Some(t) => t.to_owned(),
        None => match string(&creds["refresh_token"]) {
            Some(r) => renew(a, r, now)?,
            None => return Ok(()),
        },
    };
    match antigravity::google(a, &token, s) {
        Err(antigravity::UNSUPPORTED) => {
            s.note = Some("Google ended personal sign-in; usage is in Antigravity".into());
            Ok(())
        }
        r => r,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn expiry_in_milliseconds() {
        let v = json!({"expiry_date":1730000000000i64,"access_token":"fixture"});
        assert!(current(&v, 1730000000000).is_none());
        assert!(current(&v, 1729999000000).is_some());
        assert!(current(&Value::Null, 0).is_none());
    }
    #[test]
    fn client_is_read_from_gemini_cli_code() {
        let js = r#"var x=1;const OAUTH_CLIENT_ID = "id-1.apps";
const OAUTH_CLIENT_SECRET = "s-2";"#;
        assert_eq!(client_from(js), Some(("id-1.apps".into(), "s-2".into())));
        assert_eq!(client_from("const OAUTH_CLIENT_ID = \"a\";"), None);
    }
    #[test]
    fn only_google_login_has_a_quota() {
        assert!(google_login(&Value::Null));
        assert!(google_login(
            &json!({"security":{"auth":{"selectedType":"oauth-personal"}}})
        ));
        assert!(!google_login(
            &json!({"security":{"auth":{"selectedType":"gemini-api-key"}}})
        ));
        assert!(!google_login(&json!({"selectedAuthType":"vertex-ai"})));
    }
}
