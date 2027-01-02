// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2027 Chase Fiore

//! "Report": the engines' reports (GetReport) joined into one file, with one code for one name,
//! address or identity in all of them, and the list of what the codes stand for, which is not
//! for sending. As the routing page joins them (page/report.mjs): both are tried against
//! page/tests/report-golden.json. The asking is [`crate::control::Control::report`].

use std::collections::HashMap;
use std::time::Duration;

use anyway_control_face::wire::{ReportCodeEntry, ReportEntry, FORMAT};

/// How many engines are asked at once.
pub const AT_ONCE: usize = 8;
/// How long an engine is waited for, and how long between two asks while it makes its report.
pub const WAIT: Duration = Duration::from_secs(20);
pub const AGAIN: Duration = Duration::from_millis(400);

/// An engine that may be asked. `why`: it cannot answer ("" when it may).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportEngine {
    pub id: String,
    pub name: String,
    pub host: String,
    pub why: String,
}

/// What one engine gave.
#[derive(Debug, Clone)]
pub struct Answer {
    pub name: String,
    pub host: String,
    /// Its report, or why there is none.
    pub got: Result<Got, String>,
}

#[derive(Debug, Clone)]
pub struct Got {
    /// Both in ms since 1970, by this device's clock.
    pub asked: u64,
    pub answered: u64,
    pub report: ReportEntry,
}

/// One engine's part of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub title: String,
    pub text: String,
}

/// An engine that gave no report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    pub name: String,
    pub host: String,
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportFile {
    /// ms since 1970.
    pub made: u64,
    pub head: String,
    pub parts: Vec<Part>,
    /// The code list: never sent.
    pub list: String,
    pub failed: Vec<Failed>,
}

impl ReportFile {
    /// What is sent, if the person sends it: the head and every part.
    pub fn text(&self) -> String {
        let parts = self.parts.iter().map(|p| p.text.as_str());
        std::iter::once(self.head.as_str()).chain(parts).collect()
    }

    /// "anyway-route-report-<time, UTC>.txt".
    pub fn name(&self) -> String {
        format!("{}.txt", self.base())
    }

    /// The code list's name, marked as not for sending.
    pub fn list_name(&self) -> String {
        format!("{}-names-KEEP-PRIVATE.txt", self.base())
    }

    fn base(&self) -> String {
        let digits: String = iso(self.made)
            .chars()
            .filter(char::is_ascii_digit)
            .take(14)
            .collect();
        format!("anyway-route-report-{digits}")
    }
}

/// The codes of all parts: one for one value, numbered by word in the order first met.
#[derive(Default)]
struct Numbering {
    counts: HashMap<String, u32>,
    by_value: HashMap<String, String>,
    /// (code, value), in the order given.
    given: Vec<(String, String)>,
}

impl Numbering {
    fn next(&mut self, word: &str) -> String {
        let n = self.counts.entry(word.to_string()).or_insert(0);
        *n += 1;
        format!("{word}-{n}")
    }

    fn code(&mut self, word: &str, value: &str) -> String {
        if let Some(code) = self.by_value.get(value) {
            return code.clone();
        }
        let code = self.next(word);
        self.by_value.insert(value.to_string(), code.clone());
        self.given.push((code.clone(), value.to_string()));
        code
    }

    /// `text` of one report, with its codes made those of the file. A code the report gives no
    /// value of is its engine's alone, and has one of its own here.
    fn part(&mut self, text: &str, codes: &[ReportCodeEntry]) -> String {
        let values: HashMap<&str, &str> = codes
            .iter()
            .map(|c| (c.code.as_str(), c.value.as_str()))
            .collect();
        let mut own: HashMap<&str, String> = HashMap::new();
        let mut out = String::with_capacity(text.len());
        let mut from = 0;
        for (start, end, word) in codes_in(text) {
            let code = &text[start..end];
            let new = match values.get(code) {
                Some(value) => self.code(word, value),
                None => own.entry(code).or_insert_with(|| self.next(word)).clone(),
            };
            out.push_str(&text[from..start]);
            out.push_str(&new);
            from = end;
        }
        out.push_str(&text[from..]);
        out
    }
}

/// Where the codes stand in `text`: "word-number", with no letter, digit or "_" of ASCII at
/// either side (the page's `\b`).
fn codes_in(text: &str) -> Vec<(usize, usize, &'static str)> {
    const WORDS: [&str; 7] = ["name", "addr", "id", "path", "person", "card", "url"];
    let bytes = text.as_bytes();
    let of_word = |b: Option<&u8>| b.is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_');
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let here = (at == 0 || !of_word(bytes.get(at - 1)))
            .then(|| {
                WORDS.into_iter().find_map(|word| {
                    let rest = bytes[at..].strip_prefix(word.as_bytes())?;
                    let number = rest.strip_prefix(b"-")?;
                    let digits = number.iter().take_while(|b| b.is_ascii_digit()).count();
                    let end = at + word.len() + 1 + digits;
                    let whole = digits > 0 && number[0] != b'0' && !of_word(bytes.get(end));
                    whole.then_some((end, word))
                })
            })
            .flatten();
        match here {
            Some((end, word)) => {
                found.push((at, end, word));
                at = end;
            }
            None => at += 1,
        }
    }
    found
}

/// "2027-01-01T21:20:00.123Z", of ms since 1970.
fn iso(ms: u64) -> String {
    let (seconds, ms) = (ms / 1000, ms % 1000);
    let (days, of_day) = (seconds / 86_400, seconds % 86_400);
    // The civil date of a day number, by eras of 400 years that begin on 1 March.
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{ms:03}Z",
        of_day / 3600,
        of_day / 60 % 60,
        of_day % 60
    )
}

fn many(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// The file of `answers`. `clock`: whose clock the times are by ("page's computer", "phone").
pub fn make_file(answers: &[Answer], made: u64, clock: &str) -> ReportFile {
    let mut n = Numbering::default();
    let (mut rows, mut parts, mut failed) = (Vec::new(), Vec::new(), Vec::new());
    for a in answers {
        let (name, host) = (n.code("name", &a.name), n.code("addr", &a.host));
        let who = format!("{name} at {host}");
        let newer;
        let got = match &a.got {
            Ok(got) if got.report.format != FORMAT => {
                let format = got.report.format;
                newer = format!("report format {format}, newer than this app reads");
                Err(&newer)
            }
            Ok(got) => Ok(got),
            Err(why) => Err(why),
        };
        match got {
            Err(why) => {
                rows.push(format!("{who}: no report: {why}"));
                failed.push(Failed {
                    name: a.name.clone(),
                    host: a.host.clone(),
                    why: why.clone(),
                });
            }
            Ok(got) => {
                let text = n.part(
                    &String::from_utf8_lossy(&got.report.text.0),
                    &got.report.codes,
                );
                let size = format!("{} KB", text.len().div_ceil(1024));
                let cut = match got.report.cut {
                    true => ", older log entries left out",
                    false => "",
                };
                let (asked, answered) = (iso(got.asked), iso(got.answered));
                rows.push(format!(
                    "{who}: {size}{cut}, asked {asked}, answered {answered}"
                ));
                parts.push(Part {
                    title: format!("{} · {size}", a.name),
                    text: format!("\n######## {who}\n{text}"),
                });
            }
        }
    }
    let head = format!(
        "Anyway Route report of {} of {}, format {FORMAT}\nmade: {}, by the clock of the {clock}, as \"asked\" and \"answered\"\nthe same code is the same name, address or identity in all parts\n\n== Engines\n{}\n",
        many(parts.len(), "engine"),
        answers.len(),
        iso(made),
        rows.join("\n")
    );
    let mut list = String::from(
        "Never send this file: it says what the codes in the report stand for. It is for you alone.\nA code that is not here was kept by its engine: people, folders, sound cards, computers' own names.\n\n",
    );
    for (code, value) in &n.given {
        let value: String = value
            .chars()
            .map(|c| if c.is_control() { '\u{fffd}' } else { c })
            .collect();
        list.push_str(&format!("{code}  {value}\n"));
    }
    ReportFile {
        made,
        head,
        parts,
        list,
        failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyway_control_client::model::OcaLongBlob;
    use serde_json::Value;

    const GOLDEN: &str = include_str!("../../../page/tests/report-golden.json");

    fn text(v: &Value) -> String {
        v.as_str().unwrap_or_default().to_string()
    }

    fn answer(a: &Value) -> Answer {
        let got = match a.get("report") {
            None => Err(text(&a["why"])),
            Some(r) => Ok(Got {
                asked: a["asked"].as_u64().unwrap(),
                answered: a["answered"].as_u64().unwrap(),
                report: ReportEntry {
                    format: 1,
                    cut: r["cut"].as_bool().unwrap(),
                    text: OcaLongBlob(text(&r["text"]).into_bytes()),
                    codes: r["codes"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|c| ReportCodeEntry {
                            code: text(&c[0]),
                            value: text(&c[1]),
                        })
                        .collect(),
                },
            }),
        };
        Answer {
            name: text(&a["name"]),
            host: text(&a["host"]),
            got,
        }
    }

    #[test]
    fn the_file_is_the_one_the_page_makes_of_the_same_parts() {
        let golden: Value = serde_json::from_str(GOLDEN).unwrap();
        let answers: Vec<Answer> = golden["answers"]
            .as_array()
            .unwrap()
            .iter()
            .map(answer)
            .collect();
        let file = make_file(
            &answers,
            golden["made"].as_u64().unwrap(),
            "page's computer",
        );
        let want = &golden["expected"];
        assert_eq!(file.head, text(&want["head"]));
        let parts: Vec<(String, String)> = file
            .parts
            .iter()
            .map(|p| (p.title.clone(), p.text.clone()))
            .collect();
        let wanted: Vec<(String, String)> = want["parts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (text(&p["title"]), text(&p["text"])))
            .collect();
        assert_eq!(parts, wanted);
        assert_eq!(file.list, text(&want["list"]));
        let failed: Vec<&str> = file.failed.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(failed, ["FOH", "Left"]);
    }

    #[test]
    fn the_files_are_named_by_the_time_and_the_one_to_send_holds_head_and_parts() {
        let golden: Value = serde_json::from_str(GOLDEN).unwrap();
        let answers = [answer(&golden["answers"][1]), answer(&golden["answers"][2])];
        let file = make_file(&answers, golden["made"].as_u64().unwrap(), "phone");
        assert_eq!(file.name(), "anyway-route-report-20270101212000.txt");
        assert_eq!(
            file.list_name(),
            "anyway-route-report-20270101212000-names-KEEP-PRIVATE.txt"
        );
        let text = format!("{}{}{}", file.head, file.parts[0].text, file.parts[1].text);
        assert_eq!(file.text(), text);
    }

    #[test]
    fn a_format_newer_than_the_app_is_no_report() {
        let golden: Value = serde_json::from_str(GOLDEN).unwrap();
        let mut newer = answer(&golden["answers"][1]);
        newer.got.as_mut().unwrap().report.format = 2;
        let file = make_file(&[newer], 0, "phone");
        assert!(file.parts.is_empty());
        assert_eq!(
            file.failed[0].why,
            "report format 2, newer than this app reads"
        );
        assert!(file.head.contains("by the clock of the phone,"));
    }
}
