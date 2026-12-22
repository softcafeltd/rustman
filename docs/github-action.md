# Running a collection in GitHub Actions

`rustman-cli run` exits with status 0 when every request passed, 1 when one failed, and 2 when nothing could be run. That is enough to fail a workflow step. To see the results in the run summary and as a downloadable report, ask for a JUnit file or an HTML page as well.

## Reports

```
rustman-cli run collection.json \
  --reporter junit --out results.xml \
  --reporter html --out results.html \
  --reporter table
```

- `--reporter` is repeatable. Each `--out` belongs to the `--reporter` just before it.
- `table` (the default) prints one line per request on standard output. `json` without `--out` prints the JSON report there instead, the same as `--json`.
- `junit` and `html` need `--out`.
- Query values named `token`, `access_token`, `refresh_token`, `id_token`, `key`, `api_key`, `apikey`, `secret`, `client_secret`, `password`, `signature` or `auth` are shown as `***` in every report. Headers and bodies are not part of a report.
- The HTML page is one file with inline styles. It loads nothing from outside and runs no script.

## Example workflow

```yaml
name: API checks
on: [push, pull_request]

jobs:
  api:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4

      - name: Run the collection
        run: |
          ./rustman-cli run api/collection.json \
            --reporter junit --out results.xml \
            --reporter html --out results.html \
            --reporter table

      - name: Publish the results
        if: always()
        uses: actions/upload-artifact@v4
        with:
          name: api-results
          path: |
            results.xml
            results.html

      - name: Show failures on the pull request
        if: always()
        uses: mikepenz/action-junit-report@v4
        with:
          report_paths: results.xml
```

Adjust the first step to however your job obtains `rustman-cli` (a release download or `cargo build --release -p rustman-cli`). Values the collection needs are passed as `--var NAME=VALUE`, for example from repository secrets, or with `--env` for an environment saved in the app:

```yaml
          ./rustman-cli run api/collection.json \
            --var base_url=https://staging.example.com \
            --var token=${{ secrets.API_TOKEN }} \
            --reporter junit --out results.xml
```

Every request becomes one JUnit test case, grouped into one test suite per collection. A request that got no response, or whose script failed, is reported as an error. A request whose status is 400 or more, or whose test, check, contract or baseline failed, is reported as a failure that lists the reasons. A request skipped by a script is reported as skipped.

## Baselines and contracts

`--baseline check` compares each response with the one recorded by `--baseline record`. Baselines are kept in the app's local database, so they are meant for a machine that has the app's data, not for a fresh CI runner. A collection with an API spec attached to it, or `--spec FILE`, is checked against the spec on every run.

## Flows

`rustman-cli flow` runs one flow of a collection, by name or id, from a Rustman collection file or the app's saved data:

```yaml
      - name: Checkout flow
        run: |
          rustman-cli flow collection.json --flow Checkout \
            --var token=${{ secrets.API_TOKEN }} \
            --reporter junit --out flow.xml
```

It takes the options of `run` except the ones that pick or repeat requests. Exit status is 0 when the flow went through, 1 when a request failed and nothing is connected to its fail port, or another step went wrong, and 2 when the flow could not be run. A failed request that the flow handles counts as passed in the reports, which still show its status.

## Load testing

`rustman-cli load` runs the requests of a collection under load and checks thresholds, so a pipeline can fail when the API gets slower or starts erroring.

```yaml
      - name: Load test
        run: |
          rustman-cli load collection.json \
            --env Staging --var token=${{ secrets.API_TOKEN }} \
            --stages 10:30s,50:1m,0:15s \
            --think 200ms \
            --threshold "p95<500ms" --threshold "error_rate<1%" \
            --reporter junit --out load.xml
```

Pick one way to shape the load:

- `--vus 50 --duration 2m` holds 50 virtual users. `--duration` defaults to 30 seconds.
- `--stages 10:30s,50:1m,0:15s` ramps from the current user count to each target over the stage's time.
- `--rps 100 --duration 1m` starts 100 iterations a second regardless of how fast the API answers. `--max-vus` (default 100) caps the users it may use; an iteration that finds none free is counted as dropped.

Limits: 2000 virtual users, one hour, 50 stages. `--think` waits between a user's iterations; a plain number is milliseconds.

A threshold is `metric operator value`. Metrics are `min`, `avg`, `p50`, `p90`, `p95`, `p99`, `max` (units `us`, `ms`, `s`), `error_rate` and `checks` (percent) and `rps`. Operators are `<`, `<=`, `>` and `>=`.

The run prints a line a second to stderr, then a summary with one line per threshold. With `--reporter junit` each threshold is one test case, and a failed one is a failure. `--reporter json` and `--reporter html` write the whole summary, including the per-second series. Exit status is 0 when every threshold passed, 1 when one failed and 2 when nothing could be run. Ctrl-C stops early and still reports. Scripts run unless `--no-scripts` is given.
