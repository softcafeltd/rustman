#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    PreRequest,
    PostResponse,
    Both,
}

impl Phase {
    pub fn runs_before_request(self) -> bool {
        matches!(self, Self::PreRequest | Self::Both)
    }

    pub fn runs_after_response(self) -> bool {
        matches!(self, Self::PostResponse | Self::Both)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Snippet {
    pub title: &'static str,
    pub phase: Phase,
    pub note: &'static str,
    pub code: &'static str,
}

impl Snippet {
    /// Runs in a flow's script, which has no request or response.
    pub fn works_alone(&self) -> bool {
        !["pm.request", "pm.response", "pm.execution"]
            .iter()
            .any(|name| self.code.contains(name))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct GuideBlock {
    pub heading: &'static str,
    pub text: &'static str,
}

pub const GUIDE: &[GuideBlock] = &[
    GuideBlock {
        heading: "How scripts run",
        text: "Scripts are JavaScript with the Postman pm API. A pre-request script runs before the request is sent. A post-response script runs after the response arrives and can read it with pm.response. Order: global, collection, folders from the outside in, then the request. Each script runs on its own, so share values through variables, not through const or let.",
    },
    GuideBlock {
        heading: "Setting a variable",
        text: "pm.environment.set(\"name\", value) writes to the active environment and pm.collectionVariables.set(\"name\", value) to the collection. Use {{name}} anywhere in the request to read it. Set in a pre-request script, it applies to the request about to be sent. Set in a post-response script, it applies to the next request. pm.variables.set lasts only for the one script run and does not reach the request.",
    },
    GuideBlock {
        heading: "Not available",
        text: "setNextRequest(name), setNextRequest(null) and skipRequest() steer a collection run only: a jump goes to the first request with that name (or id), null ends the run, skipRequest in a pre-request script sends nothing. A run stops after 10 times its request count. pm.sendRequest(request, callback) sends one request, waits for it and calls back with (error, response); a script may send up to 20 and the 15 seconds cover them all. No files, no moment, lodash or Buffer. require() works for crypto-js, uuid, tv4 and ajv only. A script that runs over 15 seconds is stopped. A failed pm.test shows as a failed test and does not stop the run.",
    },
];

pub const SNIPPETS: &[Snippet] = &[
    Snippet {
        title: "Jump to another request (runner)",
        phase: Phase::PostResponse,
        note: "In a collection run, continue at \"Get profile\" instead of the next request. Use null to end the run.",
        code: "if (pm.response.code === 200) {
  pm.execution.setNextRequest(\"Get profile\");
} else {
  pm.execution.setNextRequest(null);
}",
    },
    Snippet {
        title: "Fetch a token with pm.sendRequest",
        phase: Phase::PreRequest,
        note: "Sends a login request first and stores the token. The sub-request is listed in the console and not saved to history.",
        code: "pm.sendRequest({
  url: pm.environment.get(\"auth_url\"),
  method: \"POST\",
  header: { \"Content-Type\": \"application/json\" },
  body: { mode: \"raw\", raw: JSON.stringify({ user: \"me\", password: pm.environment.get(\"password\") }) }
}, (err, res) => {
  if (!err && res.code === 200) {
    pm.environment.set(\"access_token\", res.json().access_token);
  }
});",
    },
    Snippet {
        title: "Skip this request",
        phase: Phase::PreRequest,
        note: "Sends nothing; the run reports it as skipped.",
        code: "if (!pm.environment.get(\"token\")) {
  pm.execution.skipRequest();
}",
    },
    Snippet {
        title: "Set a variable before the request",
        phase: Phase::PreRequest,
        note: "The request below can use {{order_ref}}.",
        code: "pm.environment.set(\"order_ref\", \"ORD-\" + Date.now());",
    },
    Snippet {
        title: "Set a variable after getting the response",
        phase: Phase::PostResponse,
        note: "Reads the JSON body and stores a field for the next request.",
        code: "const body = pm.response.json();\npm.environment.set(\"order_id\", body.id);",
    },
    Snippet {
        title: "Save an access token from the response",
        phase: Phase::PostResponse,
        note: "Later requests can send {{access_token}}.",
        code: "const body = pm.response.json();\npm.environment.set(\"access_token\", body.access_token);",
    },
    Snippet {
        title: "Read a variable",
        phase: Phase::Both,
        note: "Returns undefined when it is not set.",
        code: "const token = pm.environment.get(\"access_token\");\nconsole.log(\"token set:\", token !== undefined);",
    },
    Snippet {
        title: "Generate a UUID",
        phase: Phase::Both,
        note: "Use {{request_id}} in a header or body.",
        code: "const { v4: uuidv4 } = require(\"uuid\");\npm.environment.set(\"request_id\", uuidv4());",
    },
    Snippet {
        title: "Current date and time",
        phase: Phase::Both,
        note: "ISO 8601 text and epoch milliseconds, as variables.",
        code: "pm.environment.set(\"now_iso\", new Date().toISOString());\npm.environment.set(\"now_ms\", Date.now());",
    },
    Snippet {
        title: "A date relative to today",
        phase: Phase::Both,
        note: "Tomorrow as YYYY-MM-DD.",
        code: "const tomorrow = new Date(Date.now() + 24 * 60 * 60 * 1000);\npm.environment.set(\"tomorrow\", tomorrow.toISOString().slice(0, 10));",
    },
    Snippet {
        title: "Add or replace a header",
        phase: Phase::PreRequest,
        note: "Sets the header for this send only.",
        code: "pm.request.headers.upsert({ key: \"X-Trace-Id\", value: \"trace-\" + Date.now() });",
    },
    Snippet {
        title: "Rewrite a JSON body",
        phase: Phase::PreRequest,
        note: "Parses the body, changes it and writes it back.",
        code: "const body = JSON.parse(pm.request.body.raw);\nbody.timestamp = new Date().toISOString();\npm.request.body.raw = JSON.stringify(body);",
    },
    Snippet {
        title: "Check the status code",
        phase: Phase::PostResponse,
        note: "Shows in the Tests view.",
        code: "pm.test(\"Status is 200\", () => {\n    pm.response.to.have.status(200);\n});",
    },
    Snippet {
        title: "Check a field in the JSON body",
        phase: Phase::PostResponse,
        note: "Fails the test when the field is missing or different.",
        code: "pm.test(\"Body has an id\", () => {\n    const body = pm.response.json();\n    pm.expect(body).to.have.property(\"id\");\n    pm.expect(body.id).to.be.a(\"number\");\n});",
    },
    Snippet {
        title: "Check the body against a JSON Schema",
        phase: Phase::PostResponse,
        note: "Fails with the JSON pointer of each wrong value. Local $ref works; remote ones are errors.",
        code: "pm.test(\"body matches the schema\", () => {
    pm.response.to.have.jsonSchema({
        type: \"object\",
        required: [\"id\"],
        properties: { id: { type: \"integer\" } }
    });
});",
    },
    Snippet {
        title: "Check the response time",
        phase: Phase::PostResponse,
        note: "Milliseconds.",
        code: "pm.test(\"Responds in under 500 ms\", () => {\n    pm.expect(pm.response.responseTime).to.be.below(500);\n});",
    },
    Snippet {
        title: "Print to the console",
        phase: Phase::Both,
        note: "Shows in the Console view.",
        code: "console.log(\"method:\", pm.request.method, \"url:\", pm.request.url.toString());",
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_snippet_has_content_and_unique_title() {
        let mut titles: Vec<&str> = SNIPPETS.iter().map(|s| s.title).collect();
        titles.sort_unstable();
        titles.dedup();
        assert_eq!(titles.len(), SNIPPETS.len());
        assert!(
            SNIPPETS
                .iter()
                .all(|s| !s.code.trim().is_empty() && !s.note.is_empty())
        );
    }

    #[test]
    fn a_phase_says_where_it_runs() {
        assert!(Phase::Both.runs_before_request() && Phase::Both.runs_after_response());
        assert!(
            Phase::PreRequest.runs_before_request() && !Phase::PreRequest.runs_after_response()
        );
        assert!(
            !Phase::PostResponse.runs_before_request() && Phase::PostResponse.runs_after_response()
        );
    }
}
