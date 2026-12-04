use super::{Part, Payload, Plan, escape_c_like};

fn control(c: char) -> String {
    let code = c as u32;
    if code <= 0xff {
        format!("\\x{code:02X}")
    } else {
        c.to_string()
    }
}

fn lit(text: &str) -> String {
    let escaped = escape_c_like(text, '"', control).replace('$', "\\$");
    format!("\"{escaped}\"")
}

pub(super) fn curl(plan: &Plan) -> String {
    let mut out = String::from("<?php\n\n$curl = curl_init();\n\ncurl_setopt_array($curl, [\n");
    out.push_str(&format!("    CURLOPT_URL => {},\n", lit(&plan.url)));
    out.push_str("    CURLOPT_RETURNTRANSFER => true,\n    CURLOPT_FOLLOWLOCATION => true,\n");
    if plan.method.eq_ignore_ascii_case("HEAD") {
        out.push_str("    CURLOPT_NOBODY => true,\n");
    } else {
        out.push_str(&format!(
            "    CURLOPT_CUSTOMREQUEST => {},\n",
            lit(&plan.method)
        ));
    }
    let headers = plan.merged_headers();
    if !headers.is_empty() {
        out.push_str("    CURLOPT_HTTPHEADER => [\n");
        for (name, value) in &headers {
            out.push_str(&format!("        {},\n", lit(&format!("{name}: {value}"))));
        }
        out.push_str("    ],\n");
    }
    match &plan.body {
        Payload::None => {}
        Payload::Raw(text) => out.push_str(&format!("    CURLOPT_POSTFIELDS => {},\n", lit(text))),
        Payload::UrlEncoded(pairs) => out.push_str(&format!(
            "    CURLOPT_POSTFIELDS => {},\n",
            lit(&Plan::urlencoded_string(pairs))
        )),
        Payload::Multipart(parts) => {
            out.push_str("    CURLOPT_POSTFIELDS => [\n");
            for part in parts {
                match part {
                    Part::Text { name, value } => {
                        out.push_str(&format!("        {} => {},\n", lit(name), lit(value)));
                    }
                    Part::File { name, file_name } => out.push_str(&format!(
                        "        {} => new CURLFile({}),\n",
                        lit(name),
                        lit(file_name)
                    )),
                }
            }
            out.push_str("    ],\n");
        }
        Payload::File(file_name) => out.push_str(&format!(
            "    CURLOPT_POSTFIELDS => file_get_contents({}),\n",
            lit(file_name)
        )),
    }
    out.push_str("]);\n\n$response = curl_exec($curl);\n$error = curl_error($curl);\ncurl_close($curl);\n\necho $error ?: $response;\n");
    out
}
