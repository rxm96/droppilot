//! Outgoing Discord-style webhook (port of `src/main/integrations/webhook.ts`).

use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use serde_json::{json, Value};
use url::Host;

const TIMEOUT: Duration = Duration::from_secs(10);

/// Basic SSRF guard: https only, and no literal address of this machine or a
/// private network. DNS rebinding is out of scope: the user types the URL, and
/// the payload carries drop titles only.
pub fn is_allowed_url(raw: &str) -> bool {
    let Ok(url) = url::Url::parse(raw) else {
        return false;
    };
    if url.scheme() != "https" {
        return false;
    }
    match url.host() {
        Some(Host::Domain(host)) => {
            let host = host.trim_end_matches('.').to_ascii_lowercase();
            host != "localhost" && !host.ends_with(".localhost") && !host.ends_with(".local")
        }
        Some(Host::Ipv4(ip)) => is_public_v4(ip),
        Some(Host::Ipv6(ip)) => is_public_v6(ip),
        None => false,
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    ip.octets()[0] != 0 && !ip.is_loopback() && !ip.is_private() && !ip.is_link_local()
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_v4(v4);
    }
    let first = ip.segments()[0];
    let unique_local = first & 0xfe00 == 0xfc00;
    let link_local = first & 0xffc0 == 0xfe80;
    !ip.is_loopback() && !ip.is_unspecified() && !unique_local && !link_local
}

/// One attempt, no retry. `{ok, status, error?}` as the UI expects it.
pub async fn send(url: &str, body: &Value) -> Value {
    if !is_allowed_url(url) {
        return json!({"ok": false, "status": 0, "error": "invalid-url"});
    }
    let res = reqwest::Client::new()
        .post(url)
        .timeout(TIMEOUT)
        .json(body)
        .send()
        .await;
    let res = match res {
        Ok(res) => res,
        // Without the URL: it contains the webhook's secret.
        Err(err) => {
            return json!({"ok": false, "status": 0, "error": err.without_url().to_string()})
        }
    };
    let status = res.status().as_u16();
    if res.status().is_success() {
        return json!({"ok": true, "status": status});
    }
    let error = match res.headers().get("retry-after").map(|v| v.to_str()) {
        Some(Ok(after)) if status == 429 => format!("rate-limited retry-after={after}"),
        _ if status == 429 => "rate-limited".into(),
        _ => format!("http-{status}"),
    };
    json!({"ok": false, "status": status, "error": error})
}

#[cfg(test)]
mod tests {
    use super::is_allowed_url;

    #[test]
    fn only_public_https_urls_are_allowed() {
        for ok in [
            "https://discord.com/api/webhooks/1/x",
            "https://8.8.8.8/hook",
            "https://172.15.0.1/",
            "https://fd-example.com/",
        ] {
            assert!(is_allowed_url(ok), "{ok}");
        }
        for bad in [
            "",
            "not a url",
            "http://discord.com/",
            "https://localhost/",
            "https://LOCALHOST./",
            "https://nas.local/",
            "https://127.0.0.1/",
            "https://0.0.0.0/",
            "https://10.1.2.3/",
            "https://172.16.0.1/",
            "https://192.168.1.1/",
            "https://169.254.1.1/",
            "https://[::1]/",
            "https://[fd00::1]/",
            "https://[fe80::1]/",
            "https://[::ffff:127.0.0.1]/",
        ] {
            assert!(!is_allowed_url(bad), "{bad}");
        }
    }
}
