use super::{Part, Payload, Plan, escape_c_like};

fn control(c: char) -> String {
    format!("\\u{{{:x}}}", c as u32)
}

fn lit(text: &str) -> String {
    format!("\"{}\"", escape_c_like(text, '"', control))
}

pub(super) fn reqwest(plan: &Plan) -> String {
    let mut out = String::from(
        "#[tokio::main]\nasync fn main() -> Result<(), Box<dyn std::error::Error>> {\n    let client = reqwest::Client::new();\n",
    );
    if let Payload::Multipart(parts) = &plan.body {
        out.push_str("    let form = reqwest::multipart::Form::new()");
        for part in parts {
            match part {
                Part::Text { name, value } => {
                    out.push_str(&format!("\n        .text({}, {})", lit(name), lit(value)));
                }
                Part::File { name, file_name } => out.push_str(&format!(
                    "\n        .file({}, {})\n        .await?",
                    lit(name),
                    lit(file_name)
                )),
            }
        }
        out.push_str(";\n");
    }
    out.push_str(&format!(
        "    let response = client\n        .request(reqwest::Method::{}, {})",
        plan.method.to_ascii_uppercase(),
        lit(&plan.url)
    ));
    for (name, value) in plan.merged_headers() {
        out.push_str(&format!(
            "\n        .header({}, {})",
            lit(&name),
            lit(&value)
        ));
    }
    match &plan.body {
        Payload::None => {}
        Payload::Raw(text) => out.push_str(&format!("\n        .body({})", lit(text))),
        Payload::UrlEncoded(pairs) => {
            let rows: Vec<String> = pairs
                .iter()
                .map(|(k, v)| format!("({}, {})", lit(k), lit(v)))
                .collect();
            out.push_str(&format!("\n        .form(&[{}])", rows.join(", ")));
        }
        Payload::Multipart(_) => out.push_str("\n        .multipart(form)"),
        Payload::File(file_name) => out.push_str(&format!(
            "\n        .body(std::fs::read({})?)",
            lit(file_name)
        )),
    }
    out.push_str("\n        .send()\n        .await?;\n\n    println!(\"{}\", response.text().await?);\n    Ok(())\n}\n");
    out
}
