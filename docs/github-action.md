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
