use rustman_core::domain::model::Auth;
use rustman_core::domain::request::{ApiKeyLocation, HttpMethod};
use rustman_core::domain::resolved::{FieldValue, ResolvedBody, ResolvedField, ResolvedRequest};

use super::*;

fn request(
    method: HttpMethod,
    auth: Auth<String>,
    body: ResolvedBody<'static>,
) -> ResolvedRequest<'static> {
    ResolvedRequest {
        grpc: None,
        follow_redirects: true,
        method,
        url: "https://api.test/items".into(),
        query: vec![("q".into(), "a b".into())],
        headers: [("X-Tag", "1")].into_iter().collect(),
        auth,
        body,
    }
}

fn text(name: &str, value: &str) -> ResolvedField<'static> {
    ResolvedField {
        name: name.to_owned(),
        value: FieldValue::Text(value.to_owned()),
    }
}

fn file(name: &str, file_name: &'static str) -> ResolvedField<'static> {
    ResolvedField {
        name: name.to_owned(),
        value: FieldValue::File {
            file_name: Some(file_name),
            data: None,
            mime_type: None,
        },
    }
}

fn json_post() -> ResolvedRequest<'static> {
    let mut req = request(
        HttpMethod::Post,
        Auth::None,
        ResolvedBody::Json("{\"a\":\"b\\\"c\"}".into()),
    );
    req.headers.push("Content-Type", "application/json");
    req
}

fn code(lang: Lang, req: &ResolvedRequest<'static>) -> String {
    generate(lang, req, Options::default()).unwrap()
}

#[test]
#[allow(clippy::too_many_lines)]
fn a_json_post_is_generated_exactly_in_every_language() {
    let req = json_post();
    assert_eq!(
        code(Lang::JavaScriptFetch, &req),
        r####"const response = await fetch("https://api.test/items?q=a%20b", {
  method: "POST",
  headers: {
    "X-Tag": "1",
    "Content-Type": "application/json"
  },
  body: "{\"a\":\"b\\\"c\"}",
});

console.log(await response.text());
"####
    );
    assert_eq!(
        code(Lang::JavaScriptAxios, &req),
        r####"import axios from "axios";

const response = await axios.request({
  method: "post",
  url: "https://api.test/items?q=a%20b",
  headers: {
    "X-Tag": "1",
    "Content-Type": "application/json"
  },
  data: "{\"a\":\"b\\\"c\"}",
  responseType: "text",
  validateStatus: () => true,
});

console.log(response.data);
"####
    );
    assert_eq!(
        code(Lang::PythonRequests, &req),
        r####"import requests

url = "https://api.test/items?q=a%20b"
headers = {
    "X-Tag": "1",
    "Content-Type": "application/json",
}
payload = "{\"a\":\"b\\\"c\"}"

response = requests.request("POST", url, headers=headers, data=payload.encode("utf-8"))
print(response.text)
"####
    );
    assert_eq!(
        code(Lang::GoNetHttp, &req),
        r####"package main

import (
	"fmt"
	"io"
	"net/http"
	"strings"
)

func main() {
	req, err := http.NewRequest("POST", "https://api.test/items?q=a%20b", strings.NewReader("{\"a\":\"b\\\"c\"}"))
	if err != nil {
		panic(err)
	}
	req.Header.Set("X-Tag", "1")
	req.Header.Set("Content-Type", "application/json")

	res, err := http.DefaultClient.Do(req)
	if err != nil {
		panic(err)
	}
	defer res.Body.Close()

	body, err := io.ReadAll(res.Body)
	if err != nil {
		panic(err)
	}
	fmt.Println(string(body))
}
"####
    );
    assert_eq!(
        code(Lang::RustReqwest, &req),
        r####"#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = reqwest::Client::new();
    let response = client
        .request(reqwest::Method::POST, "https://api.test/items?q=a%20b")
        .header("X-Tag", "1")
        .header("Content-Type", "application/json")
        .body("{\"a\":\"b\\\"c\"}")
        .send()
        .await?;

    println!("{}", response.text().await?);
    Ok(())
}
"####
    );
    assert_eq!(
        code(Lang::JavaHttpClient, &req),
        r####"import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse;

public class Main {
    public static void main(String[] args) throws Exception {
        HttpClient client = HttpClient.newHttpClient();
        HttpRequest request = HttpRequest.newBuilder()
            .uri(URI.create("https://api.test/items?q=a%20b"))
            .header("X-Tag", "1")
            .header("Content-Type", "application/json")
            .method("POST", HttpRequest.BodyPublishers.ofString("{\"a\":\"b\\\"c\"}"))
            .build();

        HttpResponse<String> response = client.send(request, HttpResponse.BodyHandlers.ofString());
        System.out.println(response.body());
    }
}
"####
    );
    assert_eq!(
        code(Lang::CSharpHttpClient, &req),
        r####"using System;
using System.Collections.Generic;
using System.IO;
using System.Net.Http;
using System.Text;

using var client = new HttpClient();
using var request = new HttpRequestMessage(new HttpMethod("POST"), "https://api.test/items?q=a%20b");
request.Headers.TryAddWithoutValidation("X-Tag", "1");
request.Content = new StringContent("{\"a\":\"b\\\"c\"}", Encoding.UTF8);
request.Content.Headers.Remove("Content-Type");
request.Content.Headers.TryAddWithoutValidation("Content-Type", "application/json");

using var response = await client.SendAsync(request);
Console.WriteLine(await response.Content.ReadAsStringAsync());
"####
    );
    assert_eq!(
        code(Lang::PhpCurl, &req),
        r####"<?php

$curl = curl_init();

curl_setopt_array($curl, [
    CURLOPT_URL => "https://api.test/items?q=a%20b",
    CURLOPT_RETURNTRANSFER => true,
    CURLOPT_FOLLOWLOCATION => true,
    CURLOPT_CUSTOMREQUEST => "POST",
    CURLOPT_HTTPHEADER => [
        "X-Tag: 1",
        "Content-Type: application/json",
    ],
    CURLOPT_POSTFIELDS => "{\"a\":\"b\\\"c\"}",
]);

$response = curl_exec($curl);
$error = curl_error($curl);
curl_close($curl);

echo $error ?: $response;
"####
    );
}

#[allow(clippy::too_many_lines)]
fn matrix() -> Vec<(&'static str, ResolvedRequest<'static>)> {
    let auth = |auth| request(HttpMethod::Get, auth, ResolvedBody::None);
    let mut multiple = json_post();
    multiple.headers.push("Accept", "a");
    multiple.headers.push("accept", "b");
    let mut tricky = request(
        HttpMethod::Put,
        Auth::None,
        ResolvedBody::Text("l1\nl2\t\"q\" \\ $x {$y} \u{0}\u{7f} caf\u{e9} \u{65e5}".into()),
    );
    tricky.headers = [
        ("X-Quote", "say \"hi\" \\ $var"),
        ("X-Uni", "caf\u{e9}\u{65e5}"),
        ("X-Tab", "a\tb"),
    ]
    .into_iter()
    .collect();
    vec![
        ("json", json_post()),
        (
            "get",
            request(HttpMethod::Get, Auth::None, ResolvedBody::None),
        ),
        (
            "head",
            request(HttpMethod::Head, Auth::None, ResolvedBody::None),
        ),
        (
            "delete",
            request(HttpMethod::Delete, Auth::None, ResolvedBody::None),
        ),
        (
            "patch",
            request(
                HttpMethod::Patch,
                Auth::None,
                ResolvedBody::Json("{}".into()),
            ),
        ),
        (
            "options",
            request(HttpMethod::Options, Auth::None, ResolvedBody::None),
        ),
        (
            "empty-json",
            request(
                HttpMethod::Post,
                Auth::None,
                ResolvedBody::Json("  ".into()),
            ),
        ),
        (
            "urlencoded",
            request(
                HttpMethod::Post,
                Auth::None,
                ResolvedBody::UrlEncoded(vec![
                    ("a&b".into(), "c d=e".into()),
                    ("n".into(), "caf\u{e9}".into()),
                    ("n".into(), "2".into()),
                ]),
            ),
        ),
        (
            "text-multipart",
            request(
                HttpMethod::Post,
                Auth::None,
                ResolvedBody::Form(vec![text("name", "rustman")]),
            ),
        ),
        (
            "binary",
            request(
                HttpMethod::Post,
                Auth::None,
                ResolvedBody::Binary {
                    file_name: Some("photo.png"),
                    data: None,
                    mime_type: None,
                },
            ),
        ),
        (
            "multipart",
            request(
                HttpMethod::Post,
                Auth::None,
                ResolvedBody::Form(vec![
                    text("note", "hi \"there\""),
                    file("avatar", "avatar.png"),
                    file("doc", "a b.txt"),
                ]),
            ),
        ),
        (
            "graphql",
            request(
                HttpMethod::Post,
                Auth::None,
                ResolvedBody::GraphQl {
                    query: "{ me { id } }".into(),
                    variables: "{\"a\":1}".into(),
                },
            ),
        ),
        (
            "bearer",
            auth(Auth::Bearer {
                token: "tok".into(),
            }),
        ),
        (
            "basic",
            auth(Auth::Basic {
                user: "bob".into(),
                pass: "pw".into(),
            }),
        ),
        (
            "apikey-header",
            auth(Auth::ApiKey {
                name: "X-Key".into(),
                value: "k".into(),
                location: ApiKeyLocation::Header,
            }),
        ),
        (
            "cookie",
            auth(Auth::Cookie {
                cookies: "sid=1; t=2".into(),
            }),
        ),
        (
            "jwt",
            auth(Auth::Jwt {
                secret: "s".into(),
                subject: "u".into(),
            }),
        ),
        (
            "oauth2",
            auth(Auth::OAuth2 {
                prefix: "Token".into(),
                token: "abc".into(),
            }),
        ),
        ("multiple-headers", multiple),
        ("tricky", tricky),
    ]
}

fn find(name: &str) -> ResolvedRequest<'static> {
    matrix().into_iter().find(|(n, _)| *n == name).unwrap().1
}

fn others() -> impl Iterator<Item = Lang> {
    Lang::ALL.into_iter().filter(|l| *l != Lang::Curl)
}

#[test]
fn every_request_shape_generates_in_every_language() {
    for (name, req) in matrix() {
        for lang in Lang::ALL {
            let text = generate(lang, &req, Options::default())
                .unwrap_or_else(|e| panic!("{name} in {}: {e}", lang.label()));
            assert!(!text.trim().is_empty(), "{name} in {}", lang.label());
        }
    }
}

#[test]
fn every_auth_scheme_reaches_every_language() {
    for lang in others() {
        let label = lang.label();
        assert!(
            code(lang, &find("bearer")).contains("Bearer tok"),
            "{label}"
        );
        assert!(
            code(lang, &find("basic")).contains("Basic Ym9iOnB3"),
            "{label}"
        );
        assert!(
            code(lang, &find("apikey-header")).contains("X-Key"),
            "{label}"
        );
        assert!(
            code(lang, &find("cookie")).contains("sid=1; t=2"),
            "{label}"
        );
        assert!(code(lang, &find("oauth2")).contains("Token abc"), "{label}");
        assert!(code(lang, &find("jwt")).contains("Bearer eyJ"), "{label}");
    }
}

#[test]
fn keeping_variables_leaves_no_signed_jwt() {
    let kept = generate(
        Lang::PythonRequests,
        &find("jwt"),
        Options {
            keep_variables: true,
        },
    )
    .unwrap();
    assert!(kept.contains("<JWT signed with your secret>"));
    assert!(!kept.contains("eyJ"));
}

#[test]
fn a_form_goes_urlencoded_and_a_file_goes_multipart_without_a_content_type() {
    for lang in others() {
        let label = lang.label();
        let multipart = code(lang, &find("multipart"));
        assert!(multipart.contains("avatar.png"), "{label}");
        assert!(multipart.contains("a b.txt"), "{label}");
        assert!(
            !multipart
                .to_ascii_lowercase()
                .contains("application/x-www-form-urlencoded"),
            "{label}"
        );
    }
}

#[test]
fn urlencoded_values_are_percent_encoded_where_a_string_is_built() {
    assert!(
        code(Lang::JavaHttpClient, &find("urlencoded")).contains("a%26b=c%20d%3De&n=caf%C3%A9&n=2")
    );
    assert!(code(Lang::PhpCurl, &find("urlencoded")).contains("a%26b=c%20d%3De&n=caf%C3%A9&n=2"));
}

#[test]
fn repeated_header_names_are_merged_where_a_map_is_used() {
    for lang in [
        Lang::JavaScriptFetch,
        Lang::JavaScriptAxios,
        Lang::PythonRequests,
    ] {
        let text = code(lang, &find("multiple-headers"));
        assert_eq!(text.matches("\"Accept\"").count(), 1, "{}", lang.label());
        assert!(text.contains("a, b"), "{}", lang.label());
    }
}

#[test]
fn control_characters_never_reach_the_output_raw() {
    let req = find("tricky");
    for lang in others() {
        let text = code(lang, &req);
        assert!(!text.contains('\u{0}'), "{}", lang.label());
        assert!(!text.contains('\u{7f}'), "{}", lang.label());
    }
    assert!(code(Lang::PhpCurl, &req).contains("\\$x {\\$y}"));
}

#[test]
fn head_and_empty_bodies_send_no_payload() {
    assert!(code(Lang::PhpCurl, &find("head")).contains("CURLOPT_NOBODY"));
    assert!(!code(Lang::PhpCurl, &find("head")).contains("CUSTOMREQUEST"));
    assert!(!code(Lang::PhpCurl, &find("empty-json")).contains("POSTFIELDS"));
    assert!(code(Lang::JavaHttpClient, &find("get")).contains("noBody()"));
    assert!(!code(Lang::JavaScriptFetch, &find("get")).contains("body:"));
}

#[test]
fn a_bad_graphql_variable_object_is_an_error_not_a_panic() {
    let req = request(
        HttpMethod::Post,
        Auth::None,
        ResolvedBody::GraphQl {
            query: "{ a }".into(),
            variables: "[1".into(),
        },
    );
    assert!(generate(Lang::PythonRequests, &req, Options::default()).is_err());
}

#[test]
fn java_leaves_out_headers_the_client_forbids() {
    let mut req = find("json");
    req.headers.push("Host", "x");
    req.headers.push("Content-Length", "9");
    let text = code(Lang::JavaHttpClient, &req);
    assert!(!text.contains("\"Host\""));
    assert!(!text.contains("Content-Length"));
    assert!(text.contains("X-Tag"));
}

#[test]
fn digest_and_aws_signature_are_curl_only_and_never_silently_dropped() {
    let digest = request(
        HttpMethod::Get,
        Auth::Digest {
            user: "u".into(),
            pass: "p".into(),
        },
        ResolvedBody::None,
    );
    let aws = request(
        HttpMethod::Get,
        Auth::AwsSigV4 {
            access_key: "ak".into(),
            secret_key: "sk".into(),
            session_token: "tok".into(),
            region: "us-east-1".into(),
            service: "s3".into(),
        },
        ResolvedBody::None,
    );
    for lang in others() {
        assert!(
            generate(lang, &digest, Options::default()).is_err(),
            "{}",
            lang.label()
        );
        assert!(
            generate(lang, &aws, Options::default()).is_err(),
            "{}",
            lang.label()
        );
    }
    let curl = code(Lang::Curl, &digest);
    assert!(
        curl.contains("--digest") && curl.contains("--user u:p"),
        "{curl}"
    );
    let curl = code(Lang::Curl, &aws);
    assert!(curl.contains("--aws-sigv4 aws:amz:us-east-1:s3"), "{curl}");
    assert!(
        curl.contains("--user ak:sk") && curl.contains("x-amz-security-token: tok"),
        "{curl}"
    );
}

#[test]
fn curl_is_the_existing_exporter() {
    let req = find("json");
    assert_eq!(code(Lang::Curl, &req), crate::curl::export(&req).unwrap());
}

#[test]
#[ignore = "writes the matrix to RUSTMAN_CODEGEN_DUMP for syntax checks with real toolchains"]
fn dump_matrix() {
    let dir = std::path::PathBuf::from(
        std::env::var("RUSTMAN_CODEGEN_DUMP").expect("set RUSTMAN_CODEGEN_DUMP"),
    );
    let file_name = |lang: Lang| match lang {
        Lang::JavaScriptFetch => "fetch.mjs",
        Lang::JavaScriptAxios => "axios.mjs",
        Lang::PythonRequests => "code.py",
        Lang::GoNetHttp => "main.go",
        Lang::RustReqwest => "code.rs",
        Lang::JavaHttpClient => "Main.java",
        Lang::CSharpHttpClient => "code.cs",
        Lang::PhpCurl => "code.php",
        Lang::Curl | Lang::Grpcurl => "code.sh",
    };
    for (name, req) in matrix() {
        let sub = dir.join(name);
        std::fs::create_dir_all(&sub).unwrap();
        for lang in Lang::ALL {
            std::fs::write(sub.join(file_name(lang)), code(lang, &req)).unwrap();
        }
    }
}

#[test]
fn every_language_has_a_unique_label_that_round_trips() {
    for lang in Lang::ALL {
        assert_eq!(Lang::from_label(lang.label()), Some(lang));
    }
    assert_eq!(Lang::from_label("nope"), None);
    let mut labels: Vec<_> = Lang::ALL.iter().map(|l| l.label()).collect();
    labels.sort_unstable();
    labels.dedup();
    assert_eq!(labels.len(), Lang::ALL.len());
}
