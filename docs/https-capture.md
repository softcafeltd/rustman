# Capturing HTTPS traffic

Rustman's capture proxy passes HTTPS connections through without reading them. To see inside the connections to hosts you choose (**Hosts** in the **Capture** view, **Decrypt HTTPS for**), a program has to trust the certificate Rustman signs with. Rustman never installs that certificate for you.

HTTPS capture needs encrypted storage (**Settings > Security**), because the certificate's private key must never be on disk unencrypted. It is not available on a computer without an OS keyring.

## 1. Export the certificate

Open **Settings > Security > HTTPS capture certificate** and choose **Export certificate…**. The first export creates the certificate. The page shows its name and SHA-256 fingerprint, so you can recognise it later.

> **Trust it as narrowly as you can.** A system that trusts this certificate accepts any site signed with Rustman's key. Prefer the per-program settings below, and remove the certificate when you are done.

## 2. Trust it in one program (recommended)

| Program | Setting |
|---|---|
| curl | `curl --cacert rustman-ca.pem -x http://127.0.0.1:PORT https://…` |
| Node.js | `NODE_EXTRA_CA_CERTS=rustman-ca.pem` |
| Python requests | `REQUESTS_CA_BUNDLE=rustman-ca.pem` |
| Python (ssl), OpenSSL tools | `SSL_CERT_FILE=rustman-ca.pem` |
| Go (Linux) | `SSL_CERT_FILE=rustman-ca.pem` |
| Git | `git -c http.sslCAInfo=rustman-ca.pem …` |
| Java | `keytool -importcert -file rustman-ca.pem -alias rustman -keystore capture.jks`, then `-Djavax.net.ssl.trustStore=capture.jks` |
| Firefox | Settings, Privacy & Security, Certificates, View Certificates, Authorities, Import |

`REQUESTS_CA_BUNDLE` and `SSL_CERT_FILE` replace the usual list of authorities, so the program then trusts only hosts that Rustman intercepts.

## 3. Trust it in the whole system

Only when a program has no setting of its own.

**Windows (current user):**

```
certutil -user -addstore Root rustman-ca.pem
```

Remove it: run `certmgr.msc`, open Trusted Root Certification Authorities, Certificates, and delete "Rustman Local Proxy CA …".

**macOS (login keychain):**

```
security add-trusted-cert -r trustRoot -k ~/Library/Keychains/login.keychain-db rustman-ca.pem
```

Remove it: open Keychain Access, find "Rustman Local Proxy CA …" and delete it.

**Debian, Ubuntu:**

```
sudo cp rustman-ca.pem /usr/local/share/ca-certificates/rustman-ca.crt
sudo update-ca-certificates
```

Remove it: delete that file and run `sudo update-ca-certificates --fresh`.

**Fedora, RHEL:**

```
sudo cp rustman-ca.pem /etc/pki/ca-trust/source/anchors/rustman-ca.pem
sudo update-ca-trust
```

Remove it: delete that file and run `sudo update-ca-trust`.

## When a program still refuses

Some programs accept only certificates they know (pinning), and some ignore the system's list. Rustman notices the refused connection, marks the host, and passes its next connections through without decrypting them.

## Replacing the certificate

**Replace certificate** in the same place creates a new key and forgets the old one. Remove the old certificate from every program and system you added it to; the page shows its fingerprint. Then export and trust the new one.

## Changing calls

**Rules** in the Capture view apply to decrypted hosts as well. Give a rule that sets a credential, such as `Authorization`, the hosts it is for: without them it is added to every call that passes through.
