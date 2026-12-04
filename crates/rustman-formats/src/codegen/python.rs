use super::{Part, Payload, Plan, escape_c_like};

fn control(c: char) -> String {
    let code = c as u32;
    if code <= 0xff {
        format!("\\x{code:02x}")
    } else {
        format!("\\u{code:04x}")
    }
}

fn lit(text: &str) -> String {
    format!("\"{}\"", escape_c_like(text, '"', control))
}

pub(super) fn requests(plan: &Plan) -> String {
    let mut out = String::from("import requests\n\n");
    out.push_str(&format!("url = {}\n", lit(&plan.url)));
    let headers = plan.merged_headers();
    if !headers.is_empty() {
        out.push_str("headers = {\n");
        for (name, value) in &headers {
            out.push_str(&format!("    {}: {},\n", lit(name), lit(value)));
        }
        out.push_str("}\n");
    }
    let mut call = String::from("requests.request(");
    call.push_str(&lit(&plan.method));
    call.push_str(", url");
    if !headers.is_empty() {
        call.push_str(", headers=headers");
    }
    match &plan.body {
        Payload::None => {}
        Payload::Raw(text) => {
            out.push_str(&format!("payload = {}\n", lit(text)));
            call.push_str(", data=payload.encode(\"utf-8\")");
        }
        Payload::UrlEncoded(pairs) => {
            out.push_str("payload = [\n");
            for (name, value) in pairs {
                out.push_str(&format!("    ({}, {}),\n", lit(name), lit(value)));
            }
            out.push_str("]\n");
            call.push_str(", data=payload");
        }
        Payload::Multipart(parts) => {
            out.push_str("files = [\n");
            for part in parts {
                match part {
                    Part::Text { name, value } => {
                        out.push_str(&format!("    ({}, (None, {})),\n", lit(name), lit(value)));
                    }
                    Part::File { name, file_name } => out.push_str(&format!(
                        "    ({}, ({}, open({}, \"rb\"))),\n",
                        lit(name),
                        lit(file_name),
                        lit(file_name)
                    )),
                }
            }
            out.push_str("]\n");
            call.push_str(", files=files");
        }
        Payload::File(file_name) => {
            out.push_str(&format!("payload = open({}, \"rb\")\n", lit(file_name)));
            call.push_str(", data=payload");
        }
    }
    call.push(')');
    out.push_str(&format!("\nresponse = {call}\nprint(response.text)\n"));
    out
}
