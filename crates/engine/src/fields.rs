//! The fields of a meeting's row in a brainy collection (its project, its
//! topics, its people, a summary…), filled by a language model from the
//! report: what Ask filters and sorts by (client ask.rs), so that a
//! question about the last meeting on a subject is a query on fields, not
//! a search through thousands of reports. The collection is the person's:
//! the fields come with their names, types and options, and the model
//! fills those, in the report's language. The date is not asked: the
//! client sets it.

use anyhow::{Result, bail};
use serde_json::{Map, Value};

use crate::llm::{self, Options};
use crate::protocol::{Field, FieldsRequest};
use crate::report::clean;

/// The types a model fills; the others (dates, people, relations,
/// formulas…) are the client's or the person's.
pub const FILLED: &[&str] = &["text", "number", "select", "multi_select", "checkbox"];
/// The longest text value.
const TEXT_CHARS: usize = 2_000;
/// The most options of one multi-select value.
const MANY: usize = 10;
/// The longest option name.
const OPTION_CHARS: usize = 100;

const INSTRUCTIONS: &str = "\
You fill the fields of a meeting's row in the person's table of meetings, from the meeting's \
report and facts. The fields are what the person filters and sorts the meetings by, so be \
consistent from one meeting to the next.

Answer with one JSON object only, field name to value, leaving out a field the meeting says \
nothing about:
- text: a string. A summary field: two or three sentences, in the report's language. \
A field of people: their names, comma-separated, as the report calls them. A time: HH:MM.
- number: a number. A duration in minutes: the facts' minutes.
- select: one option name. Use one of the field's options when one fits, written exactly as \
it is; a new one only when none does, short and named like the others.
- multi_select: a list of option names, at most five, the same way.
- checkbox: true or false, only when the meeting says.

Rules:
- Only what the report and the facts say: never invent a project, a name or a number.
- A project or client field: the project or client the meeting is about, as the options \
name it (\"BCservice\" for a meeting about BCservice).
- A type or kind field (Tipo, Type): the kind of meeting (a call, a daily, a 1:1, a \
workshop…), never its project or client, even when an option of the field is one.
- No preamble, no comment, no code fence: the JSON object alone.";

/// The values the model at `options` gives the fields of `request`, by
/// name, checked against their types. Blocks: run it off the async
/// threads.
pub fn write(
    agent: &llm::Agent,
    options: &Options,
    request: &FieldsRequest,
) -> Result<Map<String, Value>> {
    let fields: Vec<&Field> = request
        .fields
        .iter()
        .filter(|f| FILLED.contains(&f.kind.as_str()))
        .collect();
    if fields.is_empty() {
        return Ok(Map::new());
    }
    if request.report.trim().is_empty() {
        bail!("the meeting has no report or notes to fill its fields from");
    }
    let mut user = String::from("Fields:\n");
    for f in &fields {
        user.push_str(&format!("- \"{}\" ({})", f.name, f.kind));
        if !f.options.is_empty() {
            let options: Vec<String> = f.options.iter().map(|o| format!("\"{o}\"")).collect();
            user.push_str(&format!(", options: {}", options.join(", ")));
        }
        user.push('\n');
    }
    user.push_str(&format!(
        "\nFacts: titled \"{}\", started {}, {} minutes, speakers: {}.\n\n\
         Report:\n<report>\n{}\n</report>",
        request.title,
        request.started,
        request.duration_min,
        request.speakers.join(", "),
        request.report.trim()
    ));
    let answer = clean(&llm::ask(agent, options, INSTRUCTIONS, user)?);
    let object = answer
        .find('{')
        .zip(answer.rfind('}'))
        .and_then(|(a, b)| serde_json::from_str::<Map<String, Value>>(&answer[a..=b]).ok());
    let Some(object) = object else {
        bail!("the model's fields are not a JSON object: {answer}");
    };
    Ok(checked(&fields, object))
}

/// The values whose field is asked and whose type is right, cut to size;
/// the others are dropped.
fn checked(fields: &[&Field], values: Map<String, Value>) -> Map<String, Value> {
    let option = |v: &Value| {
        v.as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(OPTION_CHARS).collect::<String>())
    };
    let mut out = Map::new();
    for (name, value) in values {
        let Some(field) = fields.iter().find(|f| f.name == name) else {
            continue;
        };
        let value = match field.kind.as_str() {
            "text" => option(&value).map(|_| {
                Value::from(
                    value
                        .as_str()
                        .unwrap_or_default()
                        .trim()
                        .chars()
                        .take(TEXT_CHARS)
                        .collect::<String>(),
                )
            }),
            "number" => value
                .as_f64()
                .or_else(|| value.as_str().and_then(|s| s.trim().parse().ok()))
                .map(Value::from),
            "select" => option(&value).map(Value::from),
            "multi_select" => {
                let names: Vec<String> = match &value {
                    Value::Array(items) => items.iter().filter_map(option).take(MANY).collect(),
                    other => option(other).into_iter().collect(),
                };
                (!names.is_empty()).then(|| Value::from(names))
            }
            "checkbox" => value.as_bool().map(Value::from),
            _ => None,
        };
        if let Some(value) = value {
            out.insert(name, value);
        }
    }
    out
}

/// The options `values` names that its select and multi-select fields
/// lack, by field: to add before the values are written.
pub fn new_options(fields: &[Field], values: &Map<String, Value>) -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    for f in fields {
        if f.kind != "select" && f.kind != "multi_select" {
            continue;
        }
        let named: Vec<String> = match values.get(&f.name) {
            Some(Value::String(s)) => vec![s.clone()],
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect(),
            _ => continue,
        };
        let new: Vec<String> = named
            .into_iter()
            .filter(|n| !f.options.contains(n))
            .collect();
        if !new.is_empty() {
            out.push((f.name.clone(), new));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn field(name: &str, kind: &str, options: &[&str]) -> Field {
        Field {
            name: name.into(),
            kind: kind.into(),
            options: options.iter().map(|o| o.to_string()).collect(),
        }
    }

    #[test]
    fn values_are_checked_against_their_fields() {
        let fields = [
            field("Progetto", "select", &["BCservice"]),
            field("Durata (min)", "number", &[]),
            field("Topics", "multi_select", &[]),
            field("Sintesi", "text", &[]),
            field("Riepilogo", "checkbox", &[]),
        ];
        let asked: Vec<&Field> = fields.iter().collect();
        let values = json!({
            "Progetto": "BCservice",
            "Durata (min)": "175",
            "Topics": "Docker",
            "Sintesi": "  ",
            "Riepilogo": "yes",
            "Unknown": "x",
        });
        let Value::Object(values) = values else {
            unreachable!()
        };
        let out = checked(&asked, values);
        assert_eq!(
            Value::Object(out.clone()),
            json!({ "Progetto": "BCservice", "Durata (min)": 175.0, "Topics": ["Docker"] })
        );
        assert!(
            new_options(&fields, &out) == vec![("Topics".to_string(), vec!["Docker".to_string()])]
        );
    }
}
