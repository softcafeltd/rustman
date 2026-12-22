(function (global) {
  "use strict";
  const input = JSON.parse(global.__input);
  delete global.__input;
  const nativeDigest = global.__digest;
  const nativeHmac = global.__hmac;
  const nativeUuid4 = global.__uuid4;
  const nativeFetch = global.__fetch;
  const nativeSchema = global.__schema;
  delete global.__digest;
  delete global.__hmac;
  delete global.__uuid4;
  delete global.__fetch;
  delete global.__schema;
  const effects = [];
  const legacyTests = {};

  function emit(effect) {
    effects.push(effect);
  }

  function show(value) {
    if (typeof value === "string") return JSON.stringify(value);
    if (typeof value === "function") return "[Function]";
    if (value === undefined) return "undefined";
    try {
      const text = JSON.stringify(value);
      return text === undefined ? String(value) : text;
    } catch (error) {
      return String(value);
    }
  }

  function logText(args) {
    return Array.prototype.map
      .call(args, (a) => (typeof a === "string" ? a : show(a)))
      .join(" ");
  }

  class AssertionError extends Error {
    constructor(message) {
      super(message);
      this.name = "AssertionError";
    }
  }

  function deepEqual(a, b) {
    if (Object.is(a, b)) return true;
    if (typeof a !== "object" || typeof b !== "object" || a === null || b === null) {
      return false;
    }
    if (Array.isArray(a) !== Array.isArray(b)) return false;
    const keysA = Object.keys(a);
    const keysB = Object.keys(b);
    if (keysA.length !== keysB.length) return false;
    return keysA.every(
      (key) => Object.prototype.hasOwnProperty.call(b, key) && deepEqual(a[key], b[key])
    );
  }

  function typeOf(value) {
    if (value === null) return "null";
    if (Array.isArray(value)) return "array";
    return typeof value;
  }

  const chainWords = [
    "to", "be", "been", "is", "that", "which", "and", "has", "have", "with",
    "at", "of", "same", "but", "does", "still", "also", "all", "any"
  ];

  class Expectation {
    constructor(value, flags) {
      this._value = value;
      this._flags = flags || {};
    }

    _flag(name) {
      return new Expectation(this._value, Object.assign({}, this._flags, { [name]: true }));
    }

    _assert(passes, failMessage, negatedMessage) {
      const ok = this._flags.not ? !passes : passes;
      if (!ok) {
        throw new AssertionError(this._flags.not ? negatedMessage : failMessage);
      }
      return this;
    }

    get not() {
      return this._flag("not");
    }

    get deep() {
      return this._flag("deep");
    }

    get nested() {
      return this._flag("nested");
    }

    get ok() {
      return this._assert(
        !!this._value,
        `expected ${show(this._value)} to be truthy`,
        `expected ${show(this._value)} to be falsy`
      );
    }

    get true() {
      return this._assert(
        this._value === true,
        `expected ${show(this._value)} to be true`,
        `expected ${show(this._value)} not to be true`
      );
    }

    get false() {
      return this._assert(
        this._value === false,
        `expected ${show(this._value)} to be false`,
        `expected ${show(this._value)} not to be false`
      );
    }

    get null() {
      return this._assert(
        this._value === null,
        `expected ${show(this._value)} to be null`,
        "expected value not to be null"
      );
    }

    get undefined() {
      return this._assert(
        this._value === undefined,
        `expected ${show(this._value)} to be undefined`,
        "expected value not to be undefined"
      );
    }

    get NaN() {
      return this._assert(
        Number.isNaN(this._value),
        `expected ${show(this._value)} to be NaN`,
        "expected value not to be NaN"
      );
    }

    get exist() {
      return this._assert(
        this._value !== null && this._value !== undefined,
        `expected ${show(this._value)} to exist`,
        `expected ${show(this._value)} not to exist`
      );
    }

    get empty() {
      const value = this._value;
      let empty;
      if (typeof value === "string" || Array.isArray(value)) empty = value.length === 0;
      else if (value && typeof value === "object") empty = Object.keys(value).length === 0;
      else throw new AssertionError(`.empty was passed non-string primitive ${show(value)}`);
      return this._assert(
        empty,
        `expected ${show(value)} to be empty`,
        `expected ${show(value)} not to be empty`
      );
    }

    equal(expected) {
      const equal = this._flags.deep ? deepEqual(this._value, expected) : this._value === expected;
      return this._assert(
        equal,
        `expected ${show(this._value)} to equal ${show(expected)}`,
        `expected ${show(this._value)} not to equal ${show(expected)}`
      );
    }

    eql(expected) {
      return this._assert(
        deepEqual(this._value, expected),
        `expected ${show(this._value)} to deeply equal ${show(expected)}`,
        `expected ${show(this._value)} not to deeply equal ${show(expected)}`
      );
    }

    include(needle) {
      const haystack = this._value;
      let found;
      if (typeof haystack === "string") {
        found = haystack.includes(needle);
      } else if (Array.isArray(haystack)) {
        found = haystack.some((item) =>
          this._flags.deep ? deepEqual(item, needle) : item === needle
        );
      } else if (haystack && typeof haystack === "object") {
        found =
          needle !== null &&
          typeof needle === "object" &&
          Object.keys(needle).every(
            (key) => Object.prototype.hasOwnProperty.call(haystack, key) && deepEqual(haystack[key], needle[key])
          );
      } else {
        throw new AssertionError(`object tested must be an array, an object, or a string, but ${typeOf(haystack)} given`);
      }
      return this._assert(
        found,
        `expected ${show(haystack)} to include ${show(needle)}`,
        `expected ${show(haystack)} not to include ${show(needle)}`
      );
    }

    string(needle) {
      return this._assert(
        typeof this._value === "string" && this._value.includes(needle),
        `expected ${show(this._value)} to contain string ${show(needle)}`,
        `expected ${show(this._value)} not to contain string ${show(needle)}`
      );
    }

    match(pattern) {
      return this._assert(
        typeof this._value === "string" && pattern.test(this._value),
        `expected ${show(this._value)} to match ${String(pattern)}`,
        `expected ${show(this._value)} not to match ${String(pattern)}`
      );
    }

    property(name, expected) {
      const target = this._value;
      let present = false;
      let actual;
      if (target !== null && target !== undefined) {
        if (this._flags.nested) {
          let current = target;
          present = true;
          for (const part of String(name).replace(/\[(\d+)\]/g, ".$1").split(".")) {
            if (current === null || current === undefined || !(part in Object(current))) {
              present = false;
              break;
            }
            current = current[part];
          }
          actual = current;
        } else {
          present = name in Object(target);
          actual = present ? target[name] : undefined;
        }
      }
      const has = arguments.length > 1 ? present && actual === expected : present;
      const detail = arguments.length > 1 ? ` of ${show(expected)}` : "";
      this._assert(
        has,
        `expected ${show(target)} to have property ${show(name)}${detail}`,
        `expected ${show(target)} not to have property ${show(name)}${detail}`
      );
      return new Expectation(actual, {});
    }

    keys(...names) {
      const flat = names.length === 1 && Array.isArray(names[0]) ? names[0] : names;
      const actual = Object.keys(this._value || {});
      const hasAll = flat.every((key) => actual.includes(key));
      return this._assert(
        hasAll && actual.length === flat.length,
        `expected ${show(actual)} to have keys ${show(flat)}`,
        `expected ${show(actual)} not to have keys ${show(flat)}`
      );
    }

    members(expected) {
      const actual = this._value;
      const same =
        Array.isArray(actual) &&
        actual.length === expected.length &&
        expected.every((item) => actual.some((other) => deepEqual(other, item)));
      return this._assert(
        same,
        `expected ${show(actual)} to have the same members as ${show(expected)}`,
        `expected ${show(actual)} not to have the same members as ${show(expected)}`
      );
    }

    oneOf(list) {
      return this._assert(
        list.some((item) => item === this._value),
        `expected ${show(this._value)} to be one of ${show(list)}`,
        `expected ${show(this._value)} not to be one of ${show(list)}`
      );
    }

    satisfy(test) {
      return this._assert(
        !!test(this._value),
        `expected ${show(this._value)} to satisfy the given function`,
        `expected ${show(this._value)} not to satisfy the given function`
      );
    }

    closeTo(expected, delta) {
      return this._assert(
        typeof this._value === "number" && Math.abs(this._value - expected) <= delta,
        `expected ${show(this._value)} to be close to ${expected} +/- ${delta}`,
        `expected ${show(this._value)} not to be close to ${expected} +/- ${delta}`
      );
    }

    a(type) {
      const actual = typeOf(this._value);
      return this._assert(
        actual === String(type).toLowerCase(),
        `expected ${show(this._value)} to be a ${type}`,
        `expected ${show(this._value)} not to be a ${type}`
      );
    }

    an(type) {
      return this.a(type);
    }

    above(limit) {
      return this._assert(
        this._value > limit,
        `expected ${show(this._value)} to be above ${show(limit)}`,
        `expected ${show(this._value)} not to be above ${show(limit)}`
      );
    }

    least(limit) {
      return this._assert(
        this._value >= limit,
        `expected ${show(this._value)} to be at least ${show(limit)}`,
        `expected ${show(this._value)} not to be at least ${show(limit)}`
      );
    }

    below(limit) {
      return this._assert(
        this._value < limit,
        `expected ${show(this._value)} to be below ${show(limit)}`,
        `expected ${show(this._value)} not to be below ${show(limit)}`
      );
    }

    most(limit) {
      return this._assert(
        this._value <= limit,
        `expected ${show(this._value)} to be at most ${show(limit)}`,
        `expected ${show(this._value)} not to be at most ${show(limit)}`
      );
    }

    within(low, high) {
      return this._assert(
        this._value >= low && this._value <= high,
        `expected ${show(this._value)} to be within ${low}..${high}`,
        `expected ${show(this._value)} not to be within ${low}..${high}`
      );
    }

    lengthOf(expected) {
      const actual = this._value === null || this._value === undefined ? undefined : this._value.length;
      return this._assert(
        actual === expected,
        `expected ${show(this._value)} to have length ${expected} but got ${actual}`,
        `expected ${show(this._value)} not to have length ${expected}`
      );
    }

    jsonSchema(schema) {
      const problems = schemaProblems(schema, this._value);
      return this._assert(
        problems.length === 0,
        `expected ${show(this._value)} to match the JSON schema: ${problemText(problems)}`,
        `expected ${show(this._value)} not to match the JSON schema`
      );
    }

    get length() {
      const target = new Expectation(
        this._value === null || this._value === undefined ? undefined : this._value.length,
        this._flags
      );
      const callable = (expected) => this.lengthOf(expected);
      Object.setPrototypeOf(callable, target);
      return callable;
    }
  }

  for (const word of chainWords) {
    Object.defineProperty(Expectation.prototype, word, {
      get() {
        return this;
      },
      configurable: true,
    });
  }

  for (const [alias, original] of [
    ["equals", "equal"], ["eq", "equal"], ["eqls", "eql"],
    ["includes", "include"], ["contain", "include"], ["contains", "include"],
    ["gt", "above"], ["greaterThan", "above"], ["gte", "least"],
    ["lt", "below"], ["lessThan", "below"], ["lte", "most"],
  ]) {
    Object.defineProperty(Expectation.prototype, alias, {
      value: Expectation.prototype[original],
      writable: true,
      configurable: true,
    });
  }

  function expect(value) {
    return new Expectation(value);
  }

  function schemaProblems(schema, data) {
    const text = (value) => (value === undefined ? "null" : JSON.stringify(value));
    return JSON.parse(nativeSchema(text(schema), text(data)));
  }

  function problemText(problems) {
    return problems
      .slice(0, 5)
      .map((problem) => `${problem.path || "/"}: ${problem.message}`)
      .join("; ");
  }

  function replaceIn(text, lookup) {
    return String(text).replace(/\{\{\s*([^{}]+?)\s*\}\}/g, (match, name) => {
      const value = lookup(name);
      return value === undefined ? match : value;
    });
  }

  function scopeOf(initial, onSet, onUnset) {
    const values = new Map(initial.map(([key, value]) => [key, value]));
    return {
      get: (name) => values.get(String(name)),
      set(name, value) {
        const text = typeof value === "string" ? value : value === undefined ? "undefined" : show(value);
        values.set(String(name), text);
        if (onSet) onSet(String(name), text);
      },
      has: (name) => values.has(String(name)),
      unset(name) {
        if (values.delete(String(name)) && onUnset) onUnset(String(name));
      },
      clear() {
        for (const name of Array.from(values.keys())) this.unset(name);
      },
      toObject: () => Object.fromEntries(values),
      replaceIn: (text) => replaceIn(text, (name) => values.get(name)),
      _values: values,
    };
  }

  const environment = scopeOf(
    input.env,
    (name, value) => emit({ t: "env", name, value }),
    (name) => emit({ t: "unset_env", name })
  );
  const collectionVariables = scopeOf(
    input.collectionVariables,
    (name, value) => emit({ t: "collection", name, value }),
    (name) => emit({ t: "unset_collection", name })
  );
  const globals = scopeOf(
    input.globals || [],
    (name, value) => emit({ t: "global", name, value }),
    (name) => emit({ t: "unset_global", name })
  );
  const local = scopeOf([]);
  const iterationData = scopeOf(input.iteration ? input.iteration.data : []);
  delete iterationData.set;
  delete iterationData.clear;
  iterationData.toJSON = iterationData.toObject;

  const resolve = (name) => {
    for (const scope of [local, iterationData, environment, collectionVariables, globals]) {
      if (scope.has(name)) return scope.get(name);
    }
    return undefined;
  };
  const variables = {
    get: (name) => resolve(String(name)),
    set: (name, value) => local.set(name, value),
    has: (name) => resolve(String(name)) !== undefined,
    unset: (name) => local.unset(name),
    clear: () => local.clear(),
    replaceIn: (text) => replaceIn(text, resolve),
    toObject() {
      return Object.assign(
        {},
        globals.toObject(),
        collectionVariables.toObject(),
        environment.toObject(),
        local.toObject()
      );
    },
  };

  function headerList(pairs, onUpsert, onRemove) {
    const rows = pairs.map(([key, value]) => ({ key, value }));
    const find = (name) => rows.find((row) => row.key.toLowerCase() === String(name).toLowerCase());
    return {
      get: (name) => (find(name) || {}).value,
      has: (name) => find(name) !== undefined,
      all: () => rows.map((row) => Object.assign({}, row)),
      toObject: () => Object.fromEntries(rows.map((row) => [row.key, row.value])),
      each(callback) {
        rows.forEach((row) => callback(Object.assign({}, row)));
      },
      count: () => rows.length,
      upsert(header) {
        if (!onUpsert) throw new Error("headers are read-only here");
        const existing = find(header.key);
        if (existing) existing.value = header.value;
        else rows.push({ key: header.key, value: header.value });
        onUpsert(header.key, String(header.value));
      },
      add(header) {
        if (!onUpsert) throw new Error("headers are read-only here");
        this.upsert(header);
      },
      remove(name) {
        if (!onRemove) throw new Error("headers are read-only here");
        const index = rows.findIndex((row) => row.key.toLowerCase() === String(name).toLowerCase());
        if (index >= 0) rows.splice(index, 1);
        onRemove(String(name));
      },
    };
  }

  function urlObject(raw) {
    const match = /^(?:([a-zA-Z][a-zA-Z0-9+.-]*):\/\/)?([^\/?#]*)([^?#]*)(?:\?([^#]*))?(?:#(.*))?$/.exec(raw) || [];
    const [, protocol, authority = "", path = "", query = ""] = match;
    const [host, port] = authority.split(":");
    return {
      protocol,
      host: host ? host.split(".") : [],
      port,
      path: path.split("/").filter(Boolean),
      toString: () => raw,
      getHost: () => host,
      getPath: () => path || "/",
      getQueryString: () => query,
      getPathWithQuery: () => (path || "/") + (query ? `?${query}` : ""),
    };
  }

  const request = {
    id: undefined,
    name: input.request.name,
    get method() {
      return input.request.method;
    },
    set method(value) {
      input.request.method = String(value).toUpperCase();
      emit({ t: "method", value: input.request.method });
    },
    get url() {
      return urlObject(input.request.url);
    },
    set url(value) {
      input.request.url = String(value);
      emit({ t: "url", value: input.request.url });
    },
    headers: headerList(
      input.request.headers,
      input.phase === "prerequest" ? (name, value) => emit({ t: "header", name, value }) : null,
      input.phase === "prerequest" ? (name) => emit({ t: "remove_header", name }) : null
    ),
    body: {
      get raw() {
        return input.request.body;
      },
      set raw(value) {
        input.request.body = String(value);
        emit({ t: "body", value: input.request.body });
      },
      get mode() {
        return input.request.body ? "raw" : undefined;
      },
      toString: () => input.request.body,
    },
  };

  function statusMatches(response, expected) {
    return typeof expected === "number" ? response.code === expected : response.status === expected;
  }

  function responseAssertions(response) {
    const fail = (message) => {
      throw new AssertionError(message);
    };
    const have = {
      status(expected) {
        if (!statusMatches(response, expected)) {
          fail(`expected response to have status ${typeof expected === "number" ? "code" : "reason"} ${show(expected)} but got ${show(typeof expected === "number" ? response.code : response.status)}`);
        }
      },
      header(name, value) {
        const actual = response.headers.get(name);
        if (actual === undefined) fail(`expected response to have header ${show(name)}`);
        if (arguments.length > 1 && actual !== value) {
          fail(`expected response header ${show(name)} to be ${show(value)} but got ${show(actual)}`);
        }
      },
      body(expected) {
        const text = response.text();
        const same = expected instanceof RegExp ? expected.test(text) : text === expected;
        if (!same) fail(`expected response body to match ${show(expected)}`);
      },
      jsonBody(path, expected) {
        let parsed;
        try {
          parsed = response.json();
        } catch (error) {
          fail("expected response to have a JSON body");
        }
        if (arguments.length > 0) {
          let current = parsed;
          for (const part of String(path).replace(/\[(\d+)\]/g, ".$1").split(".")) {
            if (current === null || current === undefined || !(part in Object(current))) {
              fail(`expected the JSON body to have ${show(path)}`);
            }
            current = current[part];
          }
          if (arguments.length > 1 && !deepEqual(current, expected)) {
            fail(`expected ${show(path)} to be ${show(expected)} but got ${show(current)}`);
          }
        }
      },
      jsonSchema(schema) {
        let parsed;
        try {
          parsed = response.json();
        } catch (error) {
          fail("expected response to have a JSON body");
        }
        const problems = schemaProblems(schema, parsed);
        if (problems.length > 0) {
          fail(`expected response to match the JSON schema: ${problemText(problems)}`);
        }
      },
    };
    const within = (low, high) => () => {
      if (!(response.code >= low && response.code <= high)) {
        fail(`expected response code ${response.code} to be in ${low}..${high}`);
      }
    };
    const be = {};
    for (const [name, check] of [
      ["ok", within(200, 299)],
      ["success", within(200, 299)],
      ["accepted", () => response.code === 202 || fail("expected status 202")],
      ["badRequest", () => response.code === 400 || fail("expected status 400")],
      ["unauthorized", () => response.code === 401 || fail("expected status 401")],
      ["forbidden", () => response.code === 403 || fail("expected status 403")],
      ["notFound", () => response.code === 404 || fail("expected status 404")],
      ["rateLimited", () => response.code === 429 || fail("expected status 429")],
      ["clientError", within(400, 499)],
      ["serverError", within(500, 599)],
      ["error", within(400, 599)],
      ["info", within(100, 199)],
      ["redirection", within(300, 399)],
    ]) {
      Object.defineProperty(be, name, {
        get() {
          check();
          return true;
        },
      });
    }
    return { have, be };
  }

  function messageList(replies) {
    const list = replies.map((data) => Object.freeze({ data }));
    Object.defineProperties(list, {
      all: { value: () => [...list] },
      idx: { value: (index) => list[index] },
      count: { value: () => list.length },
    });
    return Object.freeze(list);
  }

  function buildResponse() {
    if (!input.response) return undefined;
    const data = input.response;
    const response = {
      code: data.status,
      status: data.reason,
      responseTime: data.timeMs,
      timings: data.timings ? Object.freeze({ ...data.timings }) : undefined,
      responseSize: data.body.length,
      events: Object.freeze((data.events || []).map((event) => Object.freeze({ ...event }))),
      messages: messageList(data.messages || []),
      headers: headerList(data.headers),
      text: () => data.body,
      json() {
        return JSON.parse(data.body);
      },
    };
    response.to = responseAssertions(response);
    return response;
  }

  const response = buildResponse();

  const cookies = (() => {
    const values = new Map(input.cookies);
    return {
      get: (name) => values.get(String(name)),
      has: (name) => values.has(String(name)),
      toObject: () => Object.fromEntries(values),
    };
  })();

  function runTest(name, body) {
    let passed = true;
    try {
      if (typeof body === "function") body();
    } catch (error) {
      passed = false;
      const message = error && error.message !== undefined ? error.message : String(error);
      emit({ t: "log", text: `Test "${name}" failed: ${message}` });
    }
    emit({ t: "test", name: String(name), passed });
  }

  function unsupported(feature) {
    emit({ t: "log", text: `${feature} is not supported and was ignored` });
  }

  function setNextRequest(name) {
    emit({ t: "next", name: name === null || name === undefined ? null : String(name) });
  }

  function fetchRows(source) {
    if (!source) return [];
    if (Array.isArray(source)) {
      return source
        .filter((row) => row && !row.disabled)
        .map((row) => [String(row.key), String(row.value === undefined ? "" : row.value)]);
    }
    if (typeof source === "object") {
      return Object.entries(source).map(([key, value]) => [String(key), String(value)]);
    }
    return [];
  }

  function formEncode(rows) {
    const encode = (text) => encodeURIComponent(text).replace(/%20/g, "+");
    return rows.map(([key, value]) => `${encode(key)}=${encode(value)}`).join("&");
  }

  function multipartBody(rows) {
    const boundary = "----rustman" + nativeUuid4().replace(/-/g, "");
    let text = "";
    for (const [key, value] of rows) {
      text += `--${boundary}\r\nContent-Disposition: form-data; name="${key.replace(/"/g, "%22")}"\r\n\r\n${value}\r\n`;
    }
    return { text: text + `--${boundary}--\r\n`, type: `multipart/form-data; boundary=${boundary}` };
  }

  function fetchSpec(options) {
    const request = typeof options === "string" ? { url: options } : options || {};
    let url = request.url;
    if (url && typeof url === "object") url = url.raw !== undefined ? url.raw : String(url);
    const headers = fetchRows(request.header || request.headers);
    const hasHeader = (name) => headers.some(([key]) => key.toLowerCase() === name);
    const body = request.body;
    let text;
    let type;
    if (typeof body === "string") {
      text = body;
    } else if (body && typeof body === "object") {
      if (body.mode === "raw") {
        text = String(body.raw === undefined ? "" : body.raw);
        const language = body.options && body.options.raw && body.options.raw.language;
        if (language === "json") type = "application/json";
      } else if (body.mode === "urlencoded") {
        text = formEncode(fetchRows(body.urlencoded));
        type = "application/x-www-form-urlencoded";
      } else if (body.mode === "formdata") {
        const form = multipartBody(fetchRows(body.formdata));
        text = form.text;
        type = form.type;
      }
    }
    if (type && !hasHeader("content-type")) headers.push(["Content-Type", type]);
    const method = String(request.method || "GET").toUpperCase();
    return { method, url: String(url === undefined ? "" : url), headers, body: text };
  }

  function fetchOutcome(options) {
    let spec;
    try {
      spec = fetchSpec(options);
    } catch (error) {
      return { error: `pm.sendRequest: ${error && error.message !== undefined ? error.message : error}` };
    }
    const result = JSON.parse(nativeFetch(JSON.stringify(spec)));
    if (!result.ok) {
      emit({ t: "log", text: `→ ${spec.method} ${spec.url} failed: ${result.error}` });
      return { error: result.error };
    }
    emit({ t: "log", text: `→ ${spec.method} ${spec.url} ${result.status} (${result.timeMs} ms)` });
    const response = {
      code: result.status,
      status: result.reason,
      responseTime: result.timeMs,
      responseSize: result.body.length,
      headers: headerList(result.headers),
      text: () => result.body,
      json() {
        return JSON.parse(result.body);
      },
    };
    response.to = responseAssertions(response);
    return { response };
  }

  const pm = {
    info: {
      eventName: input.phase,
      iteration: input.iteration ? input.iteration.index : 0,
      iterationCount: input.iteration ? input.iteration.count : 1,
      requestName: input.request.name,
      requestId: input.request.id,
    },
    environment,
    collectionVariables,
    globals,
    variables,
    iterationData,
    request,
    response,
    cookies,
    expect,
    test: runTest,
    sendRequest(options, callback) {
      const outcome = fetchOutcome(options);
      if (typeof callback !== "function") return;
      if (outcome.error) {
        callback(new Error(outcome.error), undefined);
      } else {
        callback(null, outcome.response);
      }
    },
    execution: {
      setNextRequest: setNextRequest,
      skipRequest: () => emit({ t: "skip" }),
    },
  };
  pm.test.skip = (name) => emit({ t: "log", text: `Test "${name}" skipped` });
  pm.expect.fail = (message) => {
    throw new AssertionError(message || "expect.fail()");
  };

  const postman = {
    setEnvironmentVariable: (name, value) => environment.set(name, value),
    getEnvironmentVariable: (name) => environment.get(name),
    clearEnvironmentVariable: (name) => environment.unset(name),
    setGlobalVariable: (name, value) => globals.set(name, value),
    getGlobalVariable: (name) => globals.get(name),
    setNextRequest: setNextRequest,
  };

  const consoleObject = {};
  for (const level of ["log", "info", "warn", "error", "debug"]) {
    consoleObject[level] = (...args) => emit({ t: "log", text: logText(args) });
  }

  const base64Alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  global.btoa = (input) => {
    const text = String(input);
    let out = "";
    for (let i = 0; i < text.length; i += 3) {
      const a = text.charCodeAt(i);
      const b = i + 1 < text.length ? text.charCodeAt(i + 1) : NaN;
      const c = i + 2 < text.length ? text.charCodeAt(i + 2) : NaN;
      if (a > 255 || b > 255 || c > 255) {
        throw new Error("btoa: the string has characters outside Latin1");
      }
      const triple = (a << 16) | ((b || 0) << 8) | (c || 0);
      out += base64Alphabet[(triple >> 18) & 63] + base64Alphabet[(triple >> 12) & 63];
      out += Number.isNaN(b) ? "=" : base64Alphabet[(triple >> 6) & 63];
      out += Number.isNaN(c) ? "=" : base64Alphabet[triple & 63];
    }
    return out;
  };
  global.atob = (input) => {
    const text = String(input).replace(/[\s=]+$/g, "");
    let out = "";
    let bits = 0;
    let length = 0;
    for (const char of text) {
      const value = base64Alphabet.indexOf(char);
      if (value < 0) throw new Error("atob: the string is not valid base64");
      bits = (bits << 6) | value;
      length += 6;
      if (length >= 8) {
        length -= 8;
        out += String.fromCharCode((bits >> length) & 255);
      }
    }
    return out;
  };
  const hexDigits = "0123456789abcdef";
  const bytesToHex = (bytes) => {
    let out = "";
    for (const byte of bytes) out += hexDigits[byte >> 4] + hexDigits[byte & 15];
    return out;
  };
  const hexToBytes = (hex) => {
    if (hex.length % 2 !== 0 || /[^0-9a-fA-F]/.test(hex)) throw new Error("Malformed hex");
    const bytes = [];
    for (let i = 0; i < hex.length; i += 2) bytes.push(parseInt(hex.slice(i, i + 2), 16));
    return bytes;
  };
  const latin1String = (bytes) => {
    let out = "";
    for (const byte of bytes) out += String.fromCharCode(byte);
    return out;
  };
  const utf8Bytes = (text) => {
    const bytes = [];
    for (let i = 0; i < text.length; i++) {
      let code = text.charCodeAt(i);
      if (code >= 0xd800 && code < 0xdc00 && i + 1 < text.length) {
        const low = text.charCodeAt(i + 1);
        if (low >= 0xdc00 && low < 0xe000) {
          code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
          i++;
        }
      }
      if (code < 0x80) bytes.push(code);
      else if (code < 0x800) bytes.push(0xc0 | (code >> 6), 0x80 | (code & 63));
      else if (code < 0x10000) {
        bytes.push(0xe0 | (code >> 12), 0x80 | ((code >> 6) & 63), 0x80 | (code & 63));
      } else {
        bytes.push(
          0xf0 | (code >> 18),
          0x80 | ((code >> 12) & 63),
          0x80 | ((code >> 6) & 63),
          0x80 | (code & 63)
        );
      }
    }
    return bytes;
  };
  const utf8String = (bytes) => {
    let out = "";
    let i = 0;
    const next = () => {
      if (i >= bytes.length) throw new Error("Malformed UTF-8 data");
      return bytes[i++] & 63;
    };
    while (i < bytes.length) {
      const lead = bytes[i++];
      let code;
      if (lead < 0x80) code = lead;
      else if (lead >= 0xc0 && lead < 0xe0) code = ((lead & 31) << 6) | next();
      else if (lead >= 0xe0 && lead < 0xf0) code = ((lead & 15) << 12) | (next() << 6) | next();
      else if (lead >= 0xf0 && lead < 0xf8) {
        code = ((lead & 7) << 18) | (next() << 12) | (next() << 6) | next();
      } else throw new Error("Malformed UTF-8 data");
      out += String.fromCodePoint(code);
    }
    return out;
  };
  const bytesToBase64 = (bytes) => global.btoa(latin1String(bytes));
  const base64ToBytes = (text) => Array.from(global.atob(text), (char) => char.charCodeAt(0));

  class WordArray {
    constructor(bytes) {
      Object.defineProperty(this, "bytes", { value: bytes, writable: true });
    }
    get sigBytes() {
      return this.bytes.length;
    }
    get words() {
      const words = [];
      for (let i = 0; i < this.bytes.length; i += 4) {
        words.push(
          (this.bytes[i] << 24) |
            ((this.bytes[i + 1] || 0) << 16) |
            ((this.bytes[i + 2] || 0) << 8) |
            (this.bytes[i + 3] || 0)
        );
      }
      return words;
    }
    toString(encoder) {
      return (encoder || encoders.Hex).stringify(this);
    }
    concat(other) {
      this.bytes = this.bytes.concat(other.bytes);
      return this;
    }
    clone() {
      return new WordArray(this.bytes.slice());
    }
  }

  const encoders = {
    Hex: {
      parse: (text) => new WordArray(hexToBytes(String(text))),
      stringify: (words) => bytesToHex(words.bytes),
    },
    Utf8: {
      parse: (text) => new WordArray(utf8Bytes(String(text))),
      stringify: (words) => utf8String(words.bytes),
    },
    Latin1: {
      parse: (text) => new WordArray(Array.from(String(text), (char) => char.charCodeAt(0) & 255)),
      stringify: (words) => latin1String(words.bytes),
    },
    Base64: {
      parse: (text) => new WordArray(base64ToBytes(String(text))),
      stringify: (words) => bytesToBase64(words.bytes),
    },
    Base64url: {
      parse: (text) => {
        const standard = String(text).replace(/-/g, "+").replace(/_/g, "/");
        return new WordArray(base64ToBytes(standard));
      },
      stringify: (words) =>
        bytesToBase64(words.bytes).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, ""),
    },
  };

  const toBytes = (message) => {
    if (typeof message === "string") return utf8Bytes(message);
    if (message instanceof WordArray) return message.bytes;
    throw new TypeError("CryptoJS: expected a string or a WordArray");
  };
  const cryptoJs = { enc: encoders };
  for (const name of ["MD5", "SHA1", "SHA224", "SHA256", "SHA384", "SHA512"]) {
    cryptoJs[name] = (message) =>
      new WordArray(hexToBytes(nativeDigest(name, bytesToHex(toBytes(message)))));
    cryptoJs[`Hmac${name}`] = (message, key) =>
      new WordArray(hexToBytes(nativeHmac(name, bytesToHex(toBytes(key)), bytesToHex(toBytes(message)))));
  }
  cryptoJs.lib = {
    WordArray: {
      create: (words, sigBytes) => {
        if (words === undefined) return new WordArray([]);
        if (!Array.isArray(words)) return new WordArray(toBytes(words).slice());
        const bytes = [];
        for (const word of words) {
          bytes.push((word >>> 24) & 255, (word >>> 16) & 255, (word >>> 8) & 255, word & 255);
        }
        return new WordArray(sigBytes === undefined ? bytes : bytes.slice(0, sigBytes));
      },
    },
  };
  for (const name of [
    "AES", "DES", "TripleDES", "Rabbit", "RabbitLegacy", "RC4", "RC4Drop", "PBKDF2", "EvpKDF",
    "SHA3", "RIPEMD160", "HmacSHA3", "HmacRIPEMD160", "mode", "pad", "format", "kdf", "algo",
  ]) {
    Object.defineProperty(cryptoJs, name, {
      get() {
        throw new Error(`CryptoJS.${name} is not supported`);
      },
    });
  }

  const uuidPattern = /^[0-9a-f]{8}-[0-9a-f]{4}-[1-8][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;
  const uuidModule = {
    v4: () => nativeUuid4(),
    validate: (value) => typeof value === "string" && uuidPattern.test(value),
    NIL: "00000000-0000-0000-0000-000000000000",
  };

  const tv4 = {
    error: null,
    validate(data, schema) {
      const problems = schemaProblems(schema, data);
      this.error = problems.length === 0 ? null : { dataPath: problems[0].path, message: problems[0].message };
      return problems.length === 0;
    },
    validateResult(data, schema) {
      const valid = this.validate(data, schema);
      return { valid, error: this.error };
    },
  };

  class Ajv {
    constructor() {
      this.errors = null;
    }

    validate(schema, data) {
      const problems = schemaProblems(schema, data);
      this.errors = problems.length === 0 ? null : problems.map((p) => ({ instancePath: p.path, message: p.message }));
      return problems.length === 0;
    }

    compile(schema) {
      const validate = (data) => {
        const valid = this.validate(schema, data);
        validate.errors = this.errors;
        return valid;
      };
      return validate;
    }
  }

  const modules = { "crypto-js": cryptoJs, uuid: uuidModule, tv4, ajv: Ajv };
  global.require = (name) => {
    const key = String(name);
    if (Object.prototype.hasOwnProperty.call(modules, key)) return modules[key];
    throw new Error(
      `require(${show(name)}) is not supported; only ${Object.keys(modules).join(" and ")} are available`
    );
  };

  Object.defineProperties(global, {
    pm: { value: pm, configurable: true, writable: true },
    CryptoJS: { value: cryptoJs, configurable: true, writable: true },
    tv4: { value: tv4, configurable: true, writable: true },
    postman: { value: postman, configurable: true, writable: true },
    console: { value: consoleObject, configurable: true, writable: true },
    tests: { value: legacyTests, configurable: true, writable: true },
    environment: { value: Object.fromEntries(input.env), configurable: true, writable: true },
    globals: { value: Object.fromEntries(input.globals || []), configurable: true, writable: true },
    responseBody: { value: response ? response.text() : "", configurable: true, writable: true },
    responseCode: { value: response ? { code: response.code, name: response.status } : undefined, configurable: true, writable: true },
    responseHeaders: { value: response ? response.headers.toObject() : {}, configurable: true, writable: true },
    request: { value: { method: input.request.method, url: input.request.url, headers: request.headers.toObject(), data: input.request.body }, configurable: true, writable: true },
    __finish: {
      value() {
        for (const [name, passed] of Object.entries(legacyTests)) {
          effects.push({ t: "test", name, passed: !!passed });
        }
        return JSON.stringify(effects);
      },
    },
  });
})(globalThis);
