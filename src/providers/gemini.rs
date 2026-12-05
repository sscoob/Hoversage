use super::*;
fn current(creds: &Value, now: i64) -> Option<&str> {
    if creds["expiry_date"].as_i64()? <= now {
        return None;
    }
    string(&creds["access_token"])
}
pub(super) fn fetch(a: &Agent, home: &Path, s: &mut ProviderSnapshot) -> Result<()> {
    let creds = read(&home.join(".gemini/oauth_creds.json")).unwrap_or_default();
    let Some(token) = current(&creds, Utc::now().timestamp_millis()) else {
        return Ok(());
    };
    antigravity::google(a, token, s)
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn expiry_in_milliseconds() {
        let v = json!({"expiry_date":1730000000000i64,"access_token":"fixture"});
        assert!(current(&v, 1730000000000).is_none());
        assert!(current(&v, 1729999999999).is_some());
        assert!(current(&Value::Null, 0).is_none());
    }
}
