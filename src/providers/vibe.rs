use super::*;
use windows::{
    core::w,
    Win32::Security::Credentials::{CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC},
};

fn decode_blob(blob: &[u8]) -> Option<String> {
    if blob.is_empty() {
        return None;
    }
    let utf16: Vec<u16> = blob
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .collect();
    let k = blob
        .len()
        .is_multiple_of(2)
        .then(|| String::from_utf16(&utf16).ok())
        .flatten()
        .filter(|k| !k.is_empty() && k.chars().all(|c| c.is_ascii_graphic()))
        .or_else(|| String::from_utf8(blob.to_vec()).ok());
    k.map(|k| k.trim().to_owned()).filter(|k| !k.is_empty())
}

/// Vibe stores its API key in Windows Credential Manager (target "ai.mistral.vibe").
fn key() -> Option<String> {
    if let Ok(k) = std::env::var("MISTRAL_API_KEY") {
        if !k.trim().is_empty() {
            return Some(k.trim().to_owned());
        }
    }
    unsafe {
        let mut p: *mut CREDENTIALW = std::ptr::null_mut();
        CredReadW(w!("ai.mistral.vibe"), CRED_TYPE_GENERIC, 0, &mut p).ok()?;
        if p.is_null() {
            return None;
        }
        let c = &*p;
        let out = if c.CredentialBlob.is_null() || c.CredentialBlobSize == 0 {
            None
        } else {
            let blob = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
            decode_blob(blob)
        };
        CredFree(p as *const _);
        out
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
    let plan = string(&v["plan_name"]).ok_or(INVALID)?;
    let mut c = plan.chars();
    s.plan = c.next().map(|f| {
        f.to_uppercase()
            .chain(c.flat_map(char::to_lowercase))
            .collect()
    });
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
    }

    #[test]
    fn decode_blob_handles_empty_utf16_and_utf8() {
        assert_eq!(decode_blob(&[]), None);
        let utf16: Vec<u8> = "abc123".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode_blob(&utf16).as_deref(), Some("abc123"));
        assert_eq!(decode_blob(b"odd-key").as_deref(), Some("odd-key"));
    }
}
