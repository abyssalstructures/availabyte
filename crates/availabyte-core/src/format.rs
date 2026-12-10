pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    const PB: f64 = TB * 1024.0;

    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        format!("{:.1} KB", b / KB)
    } else if b < GB {
        format!("{:.1} MB", b / MB)
    } else if b < TB {
        format!("{:.1} GB", b / GB)
    } else if b < PB {
        format!("{:.2} TB", b / TB)
    } else {
        format!("{:.2} PB", b / PB)
    }
}

pub fn format_signed_bytes(delta: i64) -> String {
    if delta == 0 {
        return "0 B".to_string();
    }
    let abs = delta.unsigned_abs();
    if delta > 0 {
        format!("+{}", format_bytes(abs))
    } else {
        format!("-{}", format_bytes(abs))
    }
}

pub fn format_count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (idx, ch) in s.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

pub fn format_relative_time(mtime_secs: i64, now_secs: i64) -> String {
    if mtime_secs <= 0 {
        return "—".to_string();
    }
    let diff = now_secs.saturating_sub(mtime_secs);
    if diff < 60 {
        "Just now".to_string()
    } else if diff < 3600 {
        let mins = diff / 60;
        if mins == 1 {
            "1 min ago".to_string()
        } else {
            format!("{mins} mins ago")
        }
    } else if diff < 86_400 {
        let hrs = diff / 3600;
        if hrs == 1 {
            "1 hour ago".to_string()
        } else {
            format!("{hrs} hours ago")
        }
    } else if diff < 86_400 * 30 {
        let days = diff / 86_400;
        if days == 1 {
            "1 day ago".to_string()
        } else {
            format!("{days} days ago")
        }
    } else if diff < 86_400 * 365 {
        let months = diff / (86_400 * 30);
        format!("{months} mo ago")
    } else {
        let years = diff / (86_400 * 365);
        format!("{years} yr ago")
    }
}

pub fn unix_now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatting_outputs() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1024 * 1024 * 85), "85.0 MB");
        assert_eq!(format_bytes(1024_u64.pow(3) * 42), "42.0 GB");
        assert_eq!(format_signed_bytes(-1024 * 1024 * 10), "-10.0 MB");
        assert_eq!(format_count(1_284_910), "1,284,910");
        assert_eq!(format_relative_time(1_000, 1_000 + 7200), "2 hours ago");
        assert_eq!(
            format_relative_time(1_000, 1_000 + 86_400 * 400),
            "1 yr ago"
        );
    }
}
