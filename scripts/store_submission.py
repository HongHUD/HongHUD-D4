"""Prepare a HongHUD-D4 package update and commit it in a separate, approved job."""

import hashlib
import io
import json
import os
import re
import sys
import uuid
import zipfile
from pathlib import Path
from urllib.error import HTTPError
from urllib.parse import urlencode, urlsplit
from urllib.request import Request, urlopen


RESOURCE = "https://manage.devcenter.microsoft.com"
APP = RESOURCE + "/v1.0/my/applications/9NJB0SHCMS8P"


def request(method, url, headers=None, data=None):
    try:
        with urlopen(Request(url, data=data, headers=headers or {}, method=method), timeout=180) as response:
            return response.read()
    except HTTPError as error:
        # Blob URLs contain a signed query string. Keep URLs and tokens out of job logs.
        raise RuntimeError(f"{method} to {urlsplit(url).hostname} failed (HTTP {error.code}).") from None


def access_token():
    tenant = uuid.UUID(os.environ["STORE_TENANT_ID"])
    client = uuid.UUID(os.environ["STORE_CLIENT_ID"])
    assertion = json.loads(request(
        "GET", os.environ["ACTIONS_ID_TOKEN_REQUEST_URL"] + "&audience=api%3A%2F%2FAzureADTokenExchange",
        {"Authorization": "Bearer " + os.environ["ACTIONS_ID_TOKEN_REQUEST_TOKEN"]},
    ))["value"]
    form = urlencode({
        "client_id": str(client),
        "grant_type": "client_credentials",
        "scope": RESOURCE + "/.default",
        "client_assertion_type": "urn:ietf:params:oauth:client-assertion-type:jwt-bearer",
        "client_assertion": assertion,
    })
    result = request("POST", f"https://login.microsoftonline.com/{tenant}/oauth2/v2.0/token",
                     {"Content-Type": "application/x-www-form-urlencoded"}, form.encode())
    return json.loads(result)["access_token"]


def record(key, line):
    with open(os.environ[key], "a", encoding="utf-8") as output:
        print(line, file=output)


def version_tuple(version):
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+\.0", version):
        raise ValueError(f"Unexpected Store package version: {version}")
    return tuple(map(int, version.split(".")))


def single_x64(packages):
    matches = [p for p in packages if str(p.get("architecture")).lower() == "x64"]
    if len(matches) != 1:
        raise ValueError("Expected one published x64 package. Review the Store package layout.")
    return matches[0]


def main(action):
    version = os.environ["STORE_VERSION"]
    target = version_tuple(version)
    filename = f"HongHUD-D4-{version}-x64.msix"
    token = access_token()

    def store(method, path="", payload=None):
        body = json.dumps(payload, ensure_ascii=False).encode() if payload is not None else None
        response = request(method, APP + path, {"Authorization": "Bearer " + token,
                           "Content-Type": "application/json; charset=utf-8"}, body)
        return json.loads(response) if response else {}

    app = store("GET")
    pending = (app.get("pendingApplicationSubmission") or {}).get("id")
    if action == "create":
        if pending:
            raise RuntimeError(f"Partner Center already has submission {pending}. It was left intact.")
        published = app["lastPublishedApplicationSubmission"]["id"]
        previous = single_x64(store("GET", f"/submissions/{published}")["applicationPackages"])
        if target <= version_tuple(previous["version"]):
            raise ValueError(f"Store version {version} must exceed the published {previous['version']}.")
        draft = store("POST", "/submissions")
        submission = str(draft["id"])
        if not submission.isdigit():
            raise ValueError("Unexpected submission ID from Partner Center.")
        record("GITHUB_OUTPUT", f"submission={submission}")
        record("GITHUB_STEP_SUMMARY", f"Created Partner Center draft **{submission}** for **{version}**.")
        return

    submission = os.environ["STORE_SUBMISSION_ID"]
    if not submission.isdigit() or str(pending) != submission:
        raise RuntimeError(f"Submission {submission} is no longer the pending draft. Check Partner Center.")
    path = f"/submissions/{submission}"
    draft = store("GET", path)
    if draft["status"] != "PendingCommit":
        raise RuntimeError(f"Submission {submission} is in state {draft['status']}.")
    packages = draft["applicationPackages"]
    added = [p["fileName"] for p in packages if p["fileStatus"] == "PendingUpload"]
    if action == "commit":
        if added != [filename]:
            raise RuntimeError("The draft package list differs from the approved release.")
        store("POST", path + "/commit")
        record("GITHUB_STEP_SUMMARY", f"Microsoft accepted the commit request for **{version}**, draft **{submission}**.")
        return

    package = Path("dist/store", filename).read_bytes()
    archive = io.BytesIO()
    with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_STORED) as bundle:
        bundle.writestr(filename, package)
    upload_url = draft["fileUploadUrl"]
    if urlsplit(upload_url).scheme != "https":
        raise ValueError("Invalid Partner Center upload URL.")
    if not added:
        previous = single_x64(packages)
        previous["fileStatus"] = "PendingDelete"
        packages.append({"fileName": filename, "fileStatus": "PendingUpload",
                         "minimumDirectXVersion": "None", "minimumSystemRam": "None"})
        store("PUT", path, draft)
    elif added != [filename]:
        raise RuntimeError("Another package is pending in this draft. Check Partner Center.")
    request("PUT", upload_url, {"x-ms-blob-type": "BlockBlob", "Content-Type": "application/zip"},
            archive.getvalue())
    digest = hashlib.sha256(package).hexdigest()
    record("GITHUB_STEP_SUMMARY", f"Uploaded **{filename}** to draft **{submission}**.\n\nMSIX SHA-256: `{digest}`")


if __name__ == "__main__":
    if len(sys.argv) != 2 or sys.argv[1] not in ("create", "upload", "commit"):
        sys.exit("Usage: store_submission.py create|upload|commit")
    main(sys.argv[1])
