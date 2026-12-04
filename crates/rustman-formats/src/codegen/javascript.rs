use super::{Part, Payload, Plan};

fn lit(text: &str) -> String {
    serde_json::to_string(text)
        .unwrap_or_else(|_| "\"\"".to_owned())
        .replace('\u{7f}', "\\u007f")
}

fn headers_object(plan: &Plan, indent: &str) -> Option<String> {
    let headers = plan.merged_headers();
    if headers.is_empty() {
        return None;
    }
    let rows: Vec<String> = headers
        .iter()
        .map(|(name, value)| format!("{indent}  {}: {}", lit(name), lit(value)))
        .collect();
    Some(format!("{{\n{}\n{indent}}}", rows.join(",\n")))
}

fn pairs_array(pairs: &[(String, String)]) -> String {
    let rows: Vec<String> = pairs
        .iter()
        .map(|(k, v)| format!("[{}, {}]", lit(k), lit(v)))
        .collect();
    format!("[{}]", rows.join(", "))
}

fn form_data(parts: &[Part], has_files: bool) -> String {
    let mut out = String::new();
    if has_files {
        out.push_str("import fs from \"node:fs\";\n\n");
    }
    out.push_str("const form = new FormData();\n");
    for part in parts {
        match part {
            Part::Text { name, value } => {
                out.push_str(&format!("form.append({}, {});\n", lit(name), lit(value)));
            }
            Part::File { name, file_name } => out.push_str(&format!(
                "form.append({}, await fs.openAsBlob({}), {});\n",
                lit(name),
                lit(file_name),
                lit(file_name)
            )),
        }
    }
    out.push('\n');
    out
}

pub(super) fn fetch(plan: &Plan) -> String {
    let mut out = String::new();
    match &plan.body {
        Payload::Multipart(parts) => out.push_str(&form_data(parts, plan.has_files())),
        Payload::File(_) => out.push_str("import fs from \"node:fs\";\n\n"),
        Payload::None | Payload::Raw(_) | Payload::UrlEncoded(_) => {}
    }
    out.push_str(&format!(
        "const response = await fetch({}, {{\n  method: {},\n",
        lit(&plan.url),
        lit(&plan.method)
    ));
    if let Some(headers) = headers_object(plan, "  ") {
        out.push_str(&format!("  headers: {headers},\n"));
    }
    match &plan.body {
        Payload::None => {}
        Payload::Raw(text) => out.push_str(&format!("  body: {},\n", lit(text))),
        Payload::UrlEncoded(pairs) => out.push_str(&format!(
            "  body: new URLSearchParams({}),\n",
            pairs_array(pairs)
        )),
        Payload::Multipart(_) => out.push_str("  body: form,\n"),
        Payload::File(file_name) => out.push_str(&format!(
            "  body: await fs.openAsBlob({}),\n",
            lit(file_name)
        )),
    }
    out.push_str("});\n\nconsole.log(await response.text());\n");
    out
}

pub(super) fn axios(plan: &Plan) -> String {
    let mut out = String::new();
    if plan.has_files() {
        out.push_str("import fs from \"node:fs\";\n");
    }
    out.push_str("import axios from \"axios\";\n\n");
    if let Payload::Multipart(parts) = &plan.body {
        let form = form_data(parts, false);
        out.push_str(&form);
    }
    out.push_str(&format!(
        "const response = await axios.request({{\n  method: {},\n  url: {},\n",
        lit(&plan.method.to_ascii_lowercase()),
        lit(&plan.url)
    ));
    if let Some(headers) = headers_object(plan, "  ") {
        out.push_str(&format!("  headers: {headers},\n"));
    }
    match &plan.body {
        Payload::None => {}
        Payload::Raw(text) => out.push_str(&format!("  data: {},\n", lit(text))),
        Payload::UrlEncoded(pairs) => out.push_str(&format!(
            "  data: new URLSearchParams({}),\n",
            pairs_array(pairs)
        )),
        Payload::Multipart(_) => out.push_str("  data: form,\n"),
        Payload::File(file_name) => {
            out.push_str(&format!("  data: fs.readFileSync({}),\n", lit(file_name)));
        }
    }
    out.push_str("  responseType: \"text\",\n  validateStatus: () => true,\n});\n\nconsole.log(response.data);\n");
    out
}
