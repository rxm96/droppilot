//! Port of `src/main/twitch/watchPlaylist.ts`: pure helpers for the HLS-based
//! watch ping. Twitch credits drop minutes when the stream's segments are
//! requested like a real player does; a HEAD per segment is enough.

/// Usher URL that returns the master playlist (one variant per quality).
pub fn usher_playlist_url(login: &str, token_value: &str, signature: &str) -> String {
    let enc = |s: &str| url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
    // encodeURIComponent writes spaces as %20, form encoding as "+".
    let enc = |s: &str| enc(s).replace('+', "%20");
    format!(
        "https://usher.ttvnw.net/api/channel/hls/{}.m3u8?sig={}&token={}",
        enc(&login.trim().to_lowercase()),
        enc(signature),
        enc(token_value)
    )
}

fn url_lines(playlist: &str) -> Vec<String> {
    playlist
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("http"))
        .map(str::to_string)
        .collect()
}

/// Variants run from highest to lowest quality; the last one is the cheapest.
pub fn lowest_quality_variant_url(master: &str) -> Option<String> {
    url_lines(master).pop()
}

/// Segment URLs of a media playlist. URLs inside `#EXT…` tags are not segments.
pub fn segment_urls(media: &str) -> Vec<String> {
    url_lines(media)
}

/// Usher and the playlist hosts answer errors with JSON instead of m3u8.
/// Returns the error message, or `None` for an m3u8 body.
pub fn playlist_error(body: &str) -> Option<String> {
    let text = body.trim();
    if text.starts_with("#EXTM3U") {
        return None;
    }
    // The JSON can hold unescaped quotes inside the "url" value; drop that key first.
    let re = regex_lite::Regex::new(r#""url": ?".+}","#).expect("static regex");
    let cleaned = re.replacen(text, 1, "");
    if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&cleaned) {
        let entry = match &parsed {
            serde_json::Value::Array(a) => a.first(),
            other => Some(other),
        };
        if let Some(err) = entry.and_then(|e| e.get("error")).and_then(|e| e.as_str()) {
            if !err.is_empty() {
                return Some(err.to_string());
            }
        }
    }
    Some("unexpected playlist response".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MASTER: &str = "#EXTM3U
#EXT-X-TWITCH-INFO:NODE=\"node.hls.ttvnw.net\",MANIFEST-NODE-TYPE=\"weaver_cluster\"
#EXT-X-MEDIA:TYPE=VIDEO,GROUP-ID=\"1080p60\",NAME=\"1080p60\",AUTOSELECT=YES,DEFAULT=YES
#EXT-X-STREAM-INF:BANDWIDTH=8042999,RESOLUTION=1920x1080,VIDEO=\"1080p60\",FRAME-RATE=60.000
https://euc11.playlist.ttvnw.net/v1/playlist/1080.m3u8
#EXT-X-MEDIA:TYPE=VIDEO,GROUP-ID=\"720p60\",NAME=\"720p60\",AUTOSELECT=YES,DEFAULT=YES
#EXT-X-STREAM-INF:BANDWIDTH=3322199,RESOLUTION=1280x720,VIDEO=\"720p60\",FRAME-RATE=60.000
https://euc11.playlist.ttvnw.net/v1/playlist/720.m3u8
#EXT-X-MEDIA:TYPE=VIDEO,GROUP-ID=\"160p30\",NAME=\"160p30\",AUTOSELECT=YES,DEFAULT=YES
#EXT-X-STREAM-INF:BANDWIDTH=216299,RESOLUTION=284x160,VIDEO=\"160p30\",FRAME-RATE=30.000
https://euc11.playlist.ttvnw.net/v1/playlist/160.m3u8
";

    const MEDIA: &str = "#EXTM3U
#EXT-X-VERSION:6
#EXT-X-TARGETDURATION:6
#EXT-X-MEDIA-SEQUENCE:10613
#EXT-X-DATERANGE:ID=\"trigger-1\",CLASS=\"twitch-trigger\",X-TV-TWITCH-TRIGGER-URL=\"https://euc11.playlist.ttvnw.net/trigger\"
#EXT-X-MAP:URI=\"https://cdn.hls.ttvnw.net/v1/segment/init\"
#EXT-X-PROGRAM-DATE-TIME:2026-11-06T17:02:54.744Z
#EXTINF:2.000,live
https://cdn.hls.ttvnw.net/v1/segment/a.ts
#EXTINF:2.000,live
https://cdn.hls.ttvnw.net/v1/segment/b.ts
#EXTINF:2.000,live
https://cdn.hls.ttvnw.net/v1/segment/c.ts
";

    #[test]
    fn usher_url_encodes_like_encode_uri_component() {
        assert_eq!(
            usher_playlist_url("SomeLogin", r#"{"a":"b c"}"#, "sig123"),
            "https://usher.ttvnw.net/api/channel/hls/somelogin.m3u8?sig=sig123&token=%7B%22a%22%3A%22b%20c%22%7D"
        );
    }

    #[test]
    fn picks_lowest_variant() {
        assert_eq!(
            lowest_quality_variant_url(MASTER).as_deref(),
            Some("https://euc11.playlist.ttvnw.net/v1/playlist/160.m3u8")
        );
        assert_eq!(lowest_quality_variant_url("#EXTM3U\n"), None);
        assert_eq!(lowest_quality_variant_url(""), None);
    }

    #[test]
    fn segment_lines_only() {
        assert_eq!(
            segment_urls(MEDIA),
            vec![
                "https://cdn.hls.ttvnw.net/v1/segment/a.ts",
                "https://cdn.hls.ttvnw.net/v1/segment/b.ts",
                "https://cdn.hls.ttvnw.net/v1/segment/c.ts",
            ]
        );
        assert_eq!(
            segment_urls("#EXTM3U\r\n#EXTINF:2.000,live\r\nhttps://x/a.ts\r\n"),
            vec!["https://x/a.ts"]
        );
    }

    #[test]
    fn playlist_errors() {
        assert_eq!(playlist_error(MASTER), None);
        assert_eq!(playlist_error(MEDIA), None);
        assert_eq!(
            playlist_error(r#"[{"error":"Can not find channel"}]"#).as_deref(),
            Some("Can not find channel")
        );
        assert_eq!(
            playlist_error(r#"{"url": "https://x/"y"}", "error": "transcode does not exist"}"#)
                .as_deref(),
            Some("transcode does not exist")
        );
        assert_eq!(
            playlist_error("<html>bad gateway</html>").as_deref(),
            Some("unexpected playlist response")
        );
    }
}
