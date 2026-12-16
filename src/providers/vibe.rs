use super::*;
use windows::{
    core::w,
    Win32::Security::Credentials::{CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC},
};

struct CredGuard(*mut CREDENTIALW);

impl Drop for CredGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CredFree(self.0 as *const _);
            }
        }
    }
}

fn clean_token(s: &str) -> Option<String> {
    let trimmed = s.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    (!trimmed.is_empty() && trimmed.chars().all(|c| c.is_ascii_graphic()))
        .then(|| trimmed.to_owned())
}

fn decode_blob(blob: &[u8]) -> Option<String> {
    if blob.is_empty() {
        return None;
    }
    if blob.len().is_multiple_of(2) {
        let utf16: Vec<u16> = blob
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b))
            .collect();
        if let Some(decoded) = String::from_utf16(&utf16).ok().and_then(|s| clean_token(&s)) {
            return Some(decoded);
        }
    }
    std::str::from_utf8(blob).ok().and_then(clean_token)
}

/// Vibe stores its API key in Windows Credential Manager (target "ai.mistral.vibe").
fn key() -> Option<String> {
    if let Ok(k) = std::env::var("MISTRAL_API_KEY") {
        if let Some(cleaned) = clean_token(&k) {
            return Some(cleaned);
        }
    }
    unsafe {
        let mut p: *mut CREDENTIALW = std::ptr::null_mut();
        CredReadW(w!("ai.mistral.vibe"), CRED_TYPE_GENERIC, 0, &mut p).ok()?;
        if p.is_null() {
            return None;
        }
        let _guard = CredGuard(p);
        let c = &*p;
        if c.CredentialBlob.is_null() || c.CredentialBlobSize == 0 {
            return None;
        }
        let blob = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
        decode_blob(blob)
    }
}

pub(super) fn fetch(a: &Agent, _home: &Path, s: &mut ProviderSnapshot) -> Result<()> {
    let Some(key) = key() else { return Ok(()) };
    let data = response(
        auth(
            a.get("https://console.mistral.ai/api/vibe/whoami"),
            &key,
            "Hoversage",
        )
        .call(),
    )?;
    parse(&data, s)
}

fn parse(v: &Value, s: &mut ProviderSnapshot) -> Result<()> {
    let plan = string(&v["plan_name"])
        .filter(|p| p.len() <= 48 && p.chars().all(|c| !c.is_control()))
        .ok_or(INVALID)?;
    s.plan = Some(title_case(plan));
    // Mistral only reports Vibe usage in the signed-in web console, not to API keys.
    s.note = Some("Usage: console.mistral.ai".into());
    s.status = ProviderStatus::Connected;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn plan_name() {
        let mut s = snapshot(ProviderId::MistralVibe);
        parse(&json!({"plan_type":"CHAT","plan_name":"FREE"}), &mut s).unwrap();
        assert_eq!(s.plan.as_deref(), Some("Free"));
        assert!(parse(&json!({}), &mut snapshot(ProviderId::MistralVibe)).is_err());
        assert!(parse(
            &json!({"plan_name": "BAD\nPLAN"}),
            &mut snapshot(ProviderId::MistralVibe)
        )
        .is_err());
    }

    #[test]
    fn decode_blob_handles_empty_utf16_and_utf8() {
        assert_eq!(decode_blob(&[]), None);
        let utf16: Vec<u8> = "abc123".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode_blob(&utf16).as_deref(), Some("abc123"));
        let utf16_nul: Vec<u8> = "abc123\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(decode_blob(&utf16_nul).as_deref(), Some("abc123"));
        assert_eq!(decode_blob(b"odd-key").as_deref(), Some("odd-key"));
        assert_eq!(decode_blob(b"bad\0key"), None);
        assert_eq!(decode_blob(b"bad\nkey"), None);
        assert_eq!(decode_blob(b"   "), None);
    }
}
