use super::{Part, Payload, Plan, escape_c_like};

const RESTRICTED: [&str; 5] = ["host", "content-length", "connection", "expect", "upgrade"];
const CRLF: &str = "\\r\\n";

fn control(c: char) -> String {
    let code = c as u32;
    if code <= 0o377 {
        format!("\\{code:03o}")
    } else {
        c.to_string()
    }
}

fn lit(text: &str) -> String {
    format!("\"{}\"", escape_c_like(text, '"', control))
}

fn inner(text: &str) -> String {
    let safe = text.replace('"', "%22").replace(['\r', '\n'], " ");
    escape_c_like(&safe, '"', control)
}

fn part_head(name: &str, file: Option<&str>) -> String {
    let mut head = format!(
        "\"--\" + boundary + \"{CRLF}Content-Disposition: form-data; name=\\\"{}\\\"",
        inner(name)
    );
    if let Some(file) = file {
        head.push_str(&format!(
            "; filename=\\\"{}\\\"{CRLF}Content-Type: application/octet-stream",
            inner(file)
        ));
    }
    head.push_str(&format!("{CRLF}{CRLF}\""));
    head
}

fn multipart_body(parts: &[Part]) -> String {
    let mut out = String::from(
        "        String boundary = \"----RustmanBoundary\";\n        ByteArrayOutputStream body = new ByteArrayOutputStream();\n",
    );
    for part in parts {
        match part {
            Part::Text { name, value } => out.push_str(&format!(
                "        body.write(({} + {} + \"{CRLF}\").getBytes(StandardCharsets.UTF_8));\n",
                part_head(name, None),
                lit(value)
            )),
            Part::File { name, file_name } => out.push_str(&format!(
                "        body.write({}.getBytes(StandardCharsets.UTF_8));\n        body.write(Files.readAllBytes(Path.of({})));\n        body.write(\"{CRLF}\".getBytes(StandardCharsets.UTF_8));\n",
                part_head(name, Some(file_name)),
                lit(file_name)
            )),
        }
    }
    out.push_str(&format!(
        "        body.write((\"--\" + boundary + \"--{CRLF}\").getBytes(StandardCharsets.UTF_8));\n\n"
    ));
    out
}

pub(super) fn http_client(plan: &Plan) -> String {
    let multipart = matches!(plan.body, Payload::Multipart(_));
    let mut imports = vec![
        "java.net.URI",
        "java.net.http.HttpClient",
        "java.net.http.HttpRequest",
        "java.net.http.HttpResponse",
    ];
    if multipart {
        imports.extend([
            "java.io.ByteArrayOutputStream",
            "java.nio.charset.StandardCharsets",
        ]);
        if plan.has_files() {
            imports.extend(["java.nio.file.Files", "java.nio.file.Path"]);
        }
    }
    if matches!(plan.body, Payload::File(_)) {
        imports.push("java.nio.file.Path");
    }
    let mut out: String = imports.iter().map(|i| format!("import {i};\n")).collect();
    out.push_str(
        "\npublic class Main {\n    public static void main(String[] args) throws Exception {\n",
    );
    let publisher = match &plan.body {
        Payload::None => "HttpRequest.BodyPublishers.noBody()".to_owned(),
        Payload::Raw(text) => format!("HttpRequest.BodyPublishers.ofString({})", lit(text)),
        Payload::UrlEncoded(pairs) => format!(
            "HttpRequest.BodyPublishers.ofString({})",
            lit(&Plan::urlencoded_string(pairs))
        ),
        Payload::Multipart(parts) => {
            out.push_str(&multipart_body(parts));
            "HttpRequest.BodyPublishers.ofByteArray(body.toByteArray())".to_owned()
        }
        Payload::File(file_name) => {
            format!(
                "HttpRequest.BodyPublishers.ofFile(Path.of({}))",
                lit(file_name)
            )
        }
    };
    out.push_str(
        "        HttpClient client = HttpClient.newHttpClient();\n        HttpRequest request = HttpRequest.newBuilder()\n",
    );
    out.push_str(&format!(
        "            .uri(URI.create({}))\n",
        lit(&plan.url)
    ));
    for (name, value) in plan.merged_headers() {
        if RESTRICTED.contains(&name.to_ascii_lowercase().as_str()) {
            continue;
        }
        out.push_str(&format!(
            "            .header({}, {})\n",
            lit(&name),
            lit(&value)
        ));
    }
    if multipart {
        out.push_str(
            "            .header(\"Content-Type\", \"multipart/form-data; boundary=\" + boundary)\n",
        );
    }
    out.push_str(&format!(
        "            .method({}, {publisher})\n            .build();\n\n",
        lit(&plan.method)
    ));
    out.push_str(
        "        HttpResponse<String> response = client.send(request, HttpResponse.BodyHandlers.ofString());\n        System.out.println(response.body());\n    }\n}\n",
    );
    out
}
