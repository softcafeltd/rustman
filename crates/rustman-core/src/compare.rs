use crate::baseline::BaselineRules;
use crate::domain::response::HttpResponse;

pub fn response_text(response: &HttpResponse) -> String {
    if let Some(error) = &response.error {
        return format!("No response: {error}\n");
    }
    let rules = BaselineRules::default();
    let mut headers: Vec<(String, &str)> = response
        .headers
        .iter()
        .filter(|(name, _)| !rules.ignores_header(name))
        .map(|(name, value)| (name.to_ascii_lowercase(), value.as_str()))
        .collect();
    headers.sort();
    let mut text = format!("HTTP {} {}\n", response.status, response.status_text.trim());
    for (name, value) in headers {
        text.push_str(&format!("{name}: {value}\n"));
    }
    text.push('\n');
    text.push_str(&response.body);
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}
