//! Riconosce ciò che c'è in un testo: video, link, colori.

/// Un video di YouTube: codice e secondo da cui partire.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Video {
    pub id: String,
    pub start: u32,
}

impl Video {
    pub fn url(&self) -> String {
        format!("https://www.youtube.com/watch?v={}&t={}s", self.id, self.start)
    }
}

/// Il testo è un solo link web, senza altro intorno?
pub fn is_url(s: &str) -> bool {
    let s = s.trim();
    (s.starts_with("https://") || s.starts_with("http://")) && s.len() > 10 && !s.contains(char::is_whitespace)
}

pub fn video(s: &str) -> Option<Video> {
    let s = s.trim();
    if s.contains(char::is_whitespace) || s.len() > 2000 {
        return None;
    }
    let rest = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://")).unwrap_or(s);
    let (host, path) = rest.split_once('/')?;
    let host = host.to_ascii_lowercase();
    let path = path.split('#').next()?;
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let get = |k: &str| query.split('&').filter_map(|p| p.split_once('=')).find(|p| p.0 == k).map(|p| p.1);
    let mut parts = path.split('/');
    let id = match host.strip_prefix("www.").unwrap_or(&host) {
        "youtu.be" => parts.next()?,
        "youtube.com" | "m.youtube.com" | "music.youtube.com" | "youtube-nocookie.com" => match parts.next()? {
            "watch" => get("v")?,
            "shorts" | "live" | "embed" | "v" => parts.next()?,
            _ => return None,
        },
        _ => return None,
    };
    let ok = id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    ok.then(|| Video { id: id.into(), start: get("t").or(get("start")).map_or(0, seconds) })
}

/// Legge "90", "90s", "1m30s", "1h2m3s".
fn seconds(s: &str) -> u32 {
    let (mut total, mut n) = (0u32, 0u32);
    for c in s.chars() {
        match c {
            '0'..='9' => n = n.saturating_mul(10).saturating_add(c as u32 - 48),
            'h' => (total, n) = (total.saturating_add(n.saturating_mul(3600)), 0),
            'm' => (total, n) = (total.saturating_add(n.saturating_mul(60)), 0),
            's' => (total, n) = (total.saturating_add(n), 0),
            _ => return 0,
        }
    }
    total.saturating_add(n)
}

/// Un colore scritto come #RRGGBB.
pub fn color(s: &str) -> Option<u32> {
    let h = s.trim().strip_prefix('#')?;
    (h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u32::from_str_radix(h, 16).ok())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn riconosce_i_video() {
        for u in [
            "https://www.youtube.com/watch?v=jNQXAC9IVRw",
            "https://youtu.be/jNQXAC9IVRw?si=abc",
            "youtu.be/jNQXAC9IVRw",
            "https://m.youtube.com/watch?list=PL1&v=jNQXAC9IVRw&index=2",
            "https://www.youtube.com/shorts/jNQXAC9IVRw",
            "https://youtube.com/live/jNQXAC9IVRw?feature=share",
            " https://www.youtube.com/embed/jNQXAC9IVRw\n",
        ] {
            assert_eq!(video(u).map(|v| v.id).as_deref(), Some("jNQXAC9IVRw"), "{u}");
        }
    }

    #[test]
    fn scarta_il_resto() {
        for u in [
            "",
            "ciao",
            "https://www.youtube.com/",
            "https://www.youtube.com/@canale",
            "https://www.youtube.com/watch?v=corto",
            "https://www.youtube.com/watch?v=jNQXAC9IVR\"",
            "https://finto-youtube.com/watch?v=jNQXAC9IVRw",
            "https://youtube.com.finto.it/watch?v=jNQXAC9IVRw",
            "guarda https://youtu.be/jNQXAC9IVRw",
        ] {
            assert_eq!(video(u), None, "{u}");
        }
    }

    #[test]
    fn minuto_di_partenza() {
        for (t, s) in [("90", 90), ("90s", 90), ("1m30s", 90), ("1h2m3s", 3723), ("boh", 0), ("99999999999", u32::MAX)] {
            assert_eq!(video(&format!("https://youtu.be/jNQXAC9IVRw?t={t}")).unwrap().start, s, "{t}");
        }
    }

    #[test]
    fn colori_e_link() {
        assert_eq!(color("#D71921"), Some(0xD71921));
        assert_eq!(color("#D7192"), None);
        assert_eq!(color("D71921"), None);
        assert!(is_url("https://example.com/a"));
        assert!(!is_url("vedi https://example.com"));
    }
}
