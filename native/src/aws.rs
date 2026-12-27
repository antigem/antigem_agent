//! Narrow AWS Signature V4 signer for Bedrock Runtime Converse. Only the
//! exact regional HTTPS endpoint is eligible. No environment or metadata lookup.
use antigem_contract::{Error, Result};
use antigem_providers::{editor::Auth, plan::Plan, privacy::Privacy};
use ring::{digest, hmac};
use std::{collections::BTreeMap, fmt::Write, time::SystemTime};
use zeroize::Zeroizing;

fn digest(bytes: &[u8]) -> String {
    hex(digest::digest(&digest::SHA256, bytes).as_ref())
}
fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(&mut s, "{byte:02x}").unwrap()
    }
    s
}
fn mac(key: &[u8], s: &str) -> hmac::Tag {
    hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), s.as_bytes())
}
fn timestamp(time: SystemTime) -> Result<String> {
    let date = httpdate::fmt_http_date(time);
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]
    .iter()
    .position(|m| *m == &date[8..11])
    .ok_or(Error::InvalidMessage)?
        + 1;
    Ok(format!(
        "{}{:02}{}T{}Z",
        &date[12..16],
        month,
        &date[5..7],
        date[17..25].replace(':', "")
    ))
}
pub(crate) fn sign(
    plan: &Plan,
    key: &str,
    time: SystemTime,
    privacy: &mut Privacy,
) -> Result<Vec<(String, http::HeaderValue)>> {
    let Auth::Aws { region } = &plan.route().auth else {
        return Err(Error::Authentication);
    };
    let host = format!("bedrock-runtime.{region}.amazonaws.com");
    let expected = format!(
        "https://{host}/model/{}/converse",
        antigem_providers::editor::escape(&plan.manifest().model)
    );
    if plan.endpoint() != expected
        || plan.route().dialect != antigem_providers::editor::Dialect::Converse
    {
        return Err(Error::Denied);
    }
    let mut parts = key.split(':');
    let id = parts.next().ok_or(Error::Authentication)?;
    let secret = parts.next().ok_or(Error::Authentication)?;
    let token = parts.next();
    if parts.next().is_some()
        || id.is_empty()
        || !id.bytes().all(|b| b.is_ascii_alphanumeric())
        || secret.is_empty()
    {
        return Err(Error::Authentication);
    }
    privacy.register(id.into())?;
    privacy.register(secret.into())?;
    let stamp = timestamp(time)?;
    let day = &stamp[..8];
    let path = expected.strip_prefix(&format!("https://{host}")).unwrap();
    let canonical_path = path
        .split('/')
        .map(antigem_providers::editor::escape)
        .collect::<Vec<_>>()
        .join("/");
    let mut ctx = digest::Context::new(&digest::SHA256);
    let mut chunk = vec![0; plan.payload().chunk()];
    for offset in (0..plan.payload().len()).step_by(chunk.len()) {
        let n = chunk.len().min(plan.payload().len() - offset);
        plan.payload().read(offset, &mut chunk[..n])?;
        ctx.update(&chunk[..n]);
    }
    let body_hash = hex(ctx.finish().as_ref());
    let mut headers = BTreeMap::from([
        ("content-type", "application/json"),
        ("host", host.as_str()),
        ("x-amz-date", stamp.as_str()),
    ]);
    if let Some(token) = token {
        privacy.register(token.into())?;
        headers.insert("x-amz-security-token", token);
    }
    let signed = headers.keys().copied().collect::<Vec<_>>().join(";");
    let lines = headers
        .iter()
        .map(|(name, v)| format!("{name}:{v}\n"))
        .collect::<String>();
    let canonical = Zeroizing::new(format!(
        "POST\n{canonical_path}\n\n{lines}\n{signed}\n{body_hash}"
    ));
    let scope = format!("{day}/{region}/bedrock/aws4_request");
    let to_sign = format!(
        "AWS4-HMAC-SHA256\n{stamp}\n{scope}\n{}",
        digest(canonical.as_bytes())
    );
    let initial = Zeroizing::new(format!("AWS4{secret}"));
    let date = mac(initial.as_bytes(), day);
    let service_region = mac(date.as_ref(), region);
    let service = mac(service_region.as_ref(), "bedrock");
    let signing = mac(service.as_ref(), "aws4_request");
    let signature = hex(mac(signing.as_ref(), &to_sign).as_ref());
    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={id}/{scope}, SignedHeaders={signed}, Signature={signature}"
    );
    headers.insert("authorization", &authorization);
    headers
        .into_iter()
        .filter(|(k, _)| k.starts_with("x-amz-") || *k == "authorization")
        .map(|(name, value)| {
            let mut header =
                http::HeaderValue::from_str(value).map_err(|_| Error::Authentication)?;
            header.set_sensitive(true);
            Ok((name.to_string(), header))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use antigem_engine::Request;
    use antigem_providers::plan::{Preparation, Preset, Profile};
    #[test]
    fn fixed_converse_signature_and_wrong_origin() {
        let mut p = Profile::preset(
            Preset::Blank,
            "https://bedrock-runtime.eu-west-1.amazonaws.com/model/{model}/converse".into(),
            "manual".into(),
        );
        p.route.dialect = antigem_providers::editor::Dialect::Converse;
        p.route.auth = Auth::Aws {
            region: "eu-west-1".into(),
        };
        p.stream = false;
        let prepare = |p: &Profile| {
            Preparation {
                privacy: &Privacy::default(),
                schemas: &Default::default(),
                grant_generation: 1,
                now: 0,
                credential_version: Some(1),
            }
            .prepare(
                p,
                &Request {
                    text: "hello".into(),
                    profile_revision: 1,
                    tools: vec![],
                    pairs: vec![],
                },
            )
            .unwrap()
        };
        let mut guard = Privacy::default();
        let key = "TESTID:synthetic-secret:synthetic-session";
        let when = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1704067200);
        let signed = sign(&prepare(&p), key, when, &mut guard).unwrap();
        let auth = &signed.iter().find(|(k, _)| k == "authorization").unwrap().1;
        // Fixed expected value independently computed with Python's hmac library.
        assert!(auth.to_str().unwrap().ends_with(
            "Signature=2c0f6db28474aa9ce66feb54435cee3cfcaef9f1c2b2c024abff2fa1c18a4900"
        ));
        assert!(signed.iter().all(|(_, v)| v.is_sensitive()));
        assert!(guard.require_clean("synthetic-session").is_err());
        p.endpoint = "https://untrusted.invalid/model/{model}/converse".into();
        assert!(matches!(
            sign(&prepare(&p), key, when, &mut guard),
            Err(Error::Denied)
        ));
    }
}
