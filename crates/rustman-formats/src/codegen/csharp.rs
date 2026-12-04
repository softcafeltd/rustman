use super::{Part, Payload, Plan, escape_c_like};

fn control(c: char) -> String {
    format!("\\u{:04x}", c as u32)
}

fn lit(text: &str) -> String {
    format!("\"{}\"", escape_c_like(text, '"', control))
}

fn is_content_header(name: &str) -> bool {
    name.to_ascii_lowercase().starts_with("content-")
}

pub(super) fn http_client(plan: &Plan) -> String {
    let mut out = String::from(
        "using System;\nusing System.Collections.Generic;\nusing System.IO;\nusing System.Net.Http;\nusing System.Text;\n\nusing var client = new HttpClient();\n",
    );
    out.push_str(&format!(
        "using var request = new HttpRequestMessage(new HttpMethod({}), {});\n",
        lit(&plan.method),
        lit(&plan.url)
    ));
    let headers = plan.merged_headers();
    for (name, value) in headers.iter().filter(|(n, _)| !is_content_header(n)) {
        out.push_str(&format!(
            "request.Headers.TryAddWithoutValidation({}, {});\n",
            lit(name),
            lit(value)
        ));
    }
    match &plan.body {
        Payload::None => {}
        Payload::Raw(text) => {
            out.push_str(&format!(
                "request.Content = new StringContent({}, Encoding.UTF8);\n",
                lit(text)
            ));
            push_content_headers(&mut out, &headers);
        }
        Payload::UrlEncoded(pairs) => {
            let rows: Vec<String> = pairs
                .iter()
                .map(|(k, v)| format!("new KeyValuePair<string, string>({}, {})", lit(k), lit(v)))
                .collect();
            out.push_str(&format!(
                "request.Content = new FormUrlEncodedContent(new[] {{ {} }});\n",
                rows.join(", ")
            ));
        }
        Payload::Multipart(parts) => {
            out.push_str("var form = new MultipartFormDataContent();\n");
            for part in parts {
                match part {
                    Part::Text { name, value } => out.push_str(&format!(
                        "form.Add(new StringContent({}), {});\n",
                        lit(value),
                        lit(name)
                    )),
                    Part::File { name, file_name } => out.push_str(&format!(
                        "form.Add(new ByteArrayContent(File.ReadAllBytes({})), {}, {});\n",
                        lit(file_name),
                        lit(name),
                        lit(file_name)
                    )),
                }
            }
            out.push_str("request.Content = form;\n");
        }
        Payload::File(file_name) => {
            out.push_str(&format!(
                "request.Content = new ByteArrayContent(File.ReadAllBytes({}));\n",
                lit(file_name)
            ));
            push_content_headers(&mut out, &headers);
        }
    }
    out.push_str(
        "\nusing var response = await client.SendAsync(request);\nConsole.WriteLine(await response.Content.ReadAsStringAsync());\n",
    );
    out
}

fn push_content_headers(out: &mut String, headers: &[(String, String)]) {
    for (name, value) in headers.iter().filter(|(n, _)| is_content_header(n)) {
        out.push_str(&format!(
            "request.Content.Headers.Remove({});\nrequest.Content.Headers.TryAddWithoutValidation({}, {});\n",
            lit(name),
            lit(name),
            lit(value)
        ));
    }
}
