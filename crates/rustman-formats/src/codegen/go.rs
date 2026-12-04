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

pub(super) fn net_http(plan: &Plan) -> String {
    let mut imports = vec!["fmt", "io", "net/http"];
    let mut setup = String::new();
    let body_arg = match &plan.body {
        Payload::None => "nil".to_owned(),
        Payload::Raw(text) => {
            imports.push("strings");
            format!("strings.NewReader({})", lit(text))
        }
        Payload::UrlEncoded(pairs) => {
            imports.extend(["net/url", "strings"]);
            setup.push_str("\tform := url.Values{}\n");
            for (name, value) in pairs {
                setup.push_str(&format!("\tform.Add({}, {})\n", lit(name), lit(value)));
            }
            setup.push_str("\n\tpayload := strings.NewReader(form.Encode())\n");
            "payload".to_owned()
        }
        Payload::Multipart(parts) => {
            imports.extend(["bytes", "mime/multipart"]);
            setup.push_str(
                "\tpayload := &bytes.Buffer{}\n\twriter := multipart.NewWriter(payload)\n",
            );
            for part in parts {
                match part {
                    Part::Text { name, value } => setup.push_str(&format!(
                        "\tif err := writer.WriteField({}, {}); err != nil {{\n\t\tpanic(err)\n\t}}\n",
                        lit(name),
                        lit(value)
                    )),
                    Part::File { name, file_name } => {
                        if !imports.contains(&"os") {
                            imports.push("os");
                        }
                        setup.push_str(&format!(
                            "\t{{\n\t\tfile, err := os.Open({file})\n\t\tif err != nil {{\n\t\t\tpanic(err)\n\t\t}}\n\t\tpart, err := writer.CreateFormFile({name}, {file})\n\t\tif err != nil {{\n\t\t\tpanic(err)\n\t\t}}\n\t\tif _, err := io.Copy(part, file); err != nil {{\n\t\t\tpanic(err)\n\t\t}}\n\t\tfile.Close()\n\t}}\n",
                            file = lit(file_name),
                            name = lit(name)
                        ));
                    }
                }
            }
            setup.push_str("\tif err := writer.Close(); err != nil {\n\t\tpanic(err)\n\t}\n\n");
            "payload".to_owned()
        }
        Payload::File(file_name) => {
            imports.push("os");
            setup.push_str(&format!(
                "\tpayload, err := os.Open({})\n\tif err != nil {{\n\t\tpanic(err)\n\t}}\n\tdefer payload.Close()\n\n",
                lit(file_name)
            ));
            "payload".to_owned()
        }
    };
    let mut headers = String::new();
    for (name, value) in plan.merged_headers() {
        headers.push_str(&format!(
            "\treq.Header.Set({}, {})\n",
            lit(&name),
            lit(&value)
        ));
    }
    if matches!(plan.body, Payload::Multipart(_)) {
        headers.push_str("\treq.Header.Set(\"Content-Type\", writer.FormDataContentType())\n");
    }
    imports.sort_unstable();
    imports.dedup();
    let import_block: Vec<String> = imports.iter().map(|i| format!("\t\"{i}\"")).collect();
    let mut out = format!(
        "package main\n\nimport (\n{}\n)\n\nfunc main() {{\n",
        import_block.join("\n")
    );
    out.push_str(&setup);
    out.push_str(&format!(
        "\treq, err := http.NewRequest({}, {}, {body_arg})\n\tif err != nil {{\n\t\tpanic(err)\n\t}}\n",
        lit(&plan.method),
        lit(&plan.url)
    ));
    out.push_str(&headers);
    out.push_str(
        "\n\tres, err := http.DefaultClient.Do(req)\n\tif err != nil {\n\t\tpanic(err)\n\t}\n\tdefer res.Body.Close()\n\n\tbody, err := io.ReadAll(res.Body)\n\tif err != nil {\n\t\tpanic(err)\n\t}\n\tfmt.Println(string(body))\n}\n",
    );
    out
}
