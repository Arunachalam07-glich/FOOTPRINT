use footprint_core::{ScheduledTaskInfo, TaskState};
use std::process::Command;

pub fn get_scheduled_tasks() -> Vec<ScheduledTaskInfo> {
    let out = Vec::new();

    let output = match Command::new("schtasks")
        .args(["/query", "/fo", "CSV", "/v"])
        .output()
    {
        Ok(o) => o,
        Err(_) => return out,
    };
    if !output.status.success() {
        // Try without /v
        let output2 = match Command::new("schtasks")
            .args(["/query", "/fo", "CSV"])
            .output()
        {
            Ok(o) => o,
            Err(_) => return out,
        };
        if !output2.status.success() {
            return out;
        }
        return parse_csv(&String::from_utf8_lossy(&output2.stdout));
    }

    parse_csv(&String::from_utf8_lossy(&output.stdout))
}

fn parse_csv(text: &str) -> Vec<ScheduledTaskInfo> {
    let rows = parse_rows(text);
    if rows.is_empty() {
        return Vec::new();
    }
    let header = &rows[0];
    let idx = |name: &str| {
        header
            .iter()
            .position(|h| h.trim().eq_ignore_ascii_case(name))
    };

    let i_name = idx("TaskName");
    let i_status = idx("Status").or_else(|| idx("Scheduled Task State"));
    let i_author = idx("Author");
    let i_last = idx("Last Run Time");
    let i_next = idx("Next Run Time");
    let i_action = idx("Task To Run");

    let mut out = Vec::new();
    for row in rows.iter().skip(1) {
        if row.is_empty() {
            continue;
        }
        let name = i_name
            .and_then(|i| row.get(i))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        // Skip header repeats
        if name.eq_ignore_ascii_case("TaskName") {
            continue;
        }
        let status_str = i_status
            .and_then(|i| row.get(i))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let state = match status_str.to_lowercase().as_str() {
            "ready" => TaskState::Ready,
            "running" => TaskState::Running,
            "disabled" => TaskState::Disabled,
            _ => TaskState::Unknown,
        };
        // schtasks sometimes reports "Queued" via Status column? Handle.
        let state = if status_str.eq_ignore_ascii_case("queued") {
            TaskState::Queued
        } else {
            state
        };

        let author = i_author
            .and_then(|i| row.get(i))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("N/A"));
        let description = None;
        let mut actions = Vec::new();
        if let Some(i) = i_action {
            if let Some(v) = row.get(i) {
                let v = v.trim();
                if !v.is_empty() && !v.eq_ignore_ascii_case("N/A") {
                    actions.push(v.to_string());
                }
            }
        }
        let last_run = i_last
            .and_then(|i| row.get(i))
            .and_then(|s| parse_schtasks_date(s.trim()));
        let next_run = i_next
            .and_then(|i| row.get(i))
            .and_then(|s| parse_schtasks_date(s.trim()));

        out.push(ScheduledTaskInfo {
            name: name.clone(),
            path: name,
            state,
            author,
            description,
            last_run,
            next_run,
            actions,
        });
    }
    out
}

fn parse_schtasks_date(s: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    use chrono::NaiveDateTime;
    if s.is_empty() || s.eq_ignore_ascii_case("N/A") || s.eq_ignore_ascii_case("never") {
        return None;
    }
    // Try common formats: "12/28/2026 4:05:00 PM" or "2026-12-28 16:05:00"
    let formats = [
        "%m/%d/%Y %I:%M:%S %p",
        "%m/%d/%Y %H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
        "%d/%m/%Y %H:%M:%S",
    ];
    for f in formats {
        if let Ok(ndt) = NaiveDateTime::parse_from_str(s, f) {
            return Some(ndt.and_utc());
        }
    }
    None
}

// Minimal CSV row parser handling quoted fields.
fn parse_rows(text: &str) -> Vec<Vec<String>> {
    let mut i = 0;
    let bytes: Vec<char> = text.chars().collect();
    let n = bytes.len();
    // We'll build fields and rows.
    let mut rows2: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut f = String::new();
    let mut inq = false;
    let mut field_started = false;

    while i < n {
        let c = bytes[i];
        if inq {
            if c == '"' {
                if i + 1 < n && bytes[i + 1] == '"' {
                    f.push('"');
                    i += 2;
                    continue;
                } else {
                    inq = false;
                    i += 1;
                    continue;
                }
            } else {
                f.push(c);
                i += 1;
                continue;
            }
        } else {
            match c {
                '"' => {
                    inq = true;
                    field_started = true;
                    i += 1;
                }
                ',' => {
                    row.push(f.clone());
                    f.clear();
                    field_started = true;
                    i += 1;
                }
                '\n' => {
                    row.push(f.clone());
                    f.clear();
                    // Only push non-empty rows
                    if !row.iter().all(|s| s.trim().is_empty()) {
                        rows2.push(row.clone());
                    }
                    row.clear();
                    field_started = false;
                    i += 1;
                }
                '\r' => {
                    i += 1;
                }
                _ => {
                    f.push(c);
                    field_started = true;
                    i += 1;
                }
            }
        }
    }
    // trailing field/row
    if field_started || !f.is_empty() || !row.is_empty() {
        row.push(f);
        if !row.iter().all(|s| s.trim().is_empty()) {
            rows2.push(row);
        }
    }

    rows2
}

#[cfg(test)]
mod tests {
    use super::parse_rows;

    #[test]
    fn quoted_fields_with_commas() {
        let text = r#""TaskName","Status","Author"
"\Microsoft\Foo, Bar","Ready","DOMAIN\user"
"#;
        let rows = parse_rows(text);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1][0], r#"\Microsoft\Foo, Bar"#);
        assert_eq!(rows[1][2], r#"DOMAIN\user"#);
    }

    #[test]
    fn empty_result() {
        let rows = parse_rows("");
        assert!(rows.is_empty());
    }

    #[test]
    fn unicode_field() {
        let text = r#""TaskName","Author"
"Tache","Utilisateur"
"#;
        let rows = parse_rows(text);
        assert_eq!(rows[1][1], "Utilisateur");
    }
}
