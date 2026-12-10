"""Pull signed stable releases; expose the manifest only after the immutable ZIP is ready."""
import base64
import fcntl
import hashlib
import json
from pathlib import Path
import re
import sys
from urllib.error import HTTPError
from urllib.request import urlopen
from xml.etree import ElementTree

from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.asymmetric import padding, rsa

BASE = "https://github.com/HongHUD/HongHUD-D4/releases"
ROOT = Path("/var/lib/honghud-releases")
KEY = Path("/etc/honghud-origin/public.xml")


def verified(raw):
    envelope = json.loads(raw)
    body = base64.b64decode(envelope["payload"], validate=True)
    xml = ElementTree.parse(KEY)
    def number(field):
        return int.from_bytes(base64.b64decode(xml.findtext(field), validate=True), "big")
    public = rsa.RSAPublicNumbers(number("Exponent"), number("Modulus")).public_key()
    public.verify(base64.b64decode(envelope["signature"],validate=True),body,padding.PKCS1v15(),hashes.SHA256())
    data = json.loads(body)
    if (data["schema"] != 1 or not re.fullmatch(r"v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)",data["version"])
            or not re.fullmatch("[0-9a-f]{64}",data["sha256"]) or not 0 < data["size"] <= 2**31):
        raise ValueError("invalid signed payload")
    return data


def sync(bootstrap=None):
    if bootstrap:
        raw = Path(bootstrap).read_bytes()
    else:
        try:
            with urlopen(BASE+"/latest/download/latest.json",timeout=30) as response:
                raw = response.read(32769)
        except HTTPError as error:
            if error.code == 404:
                return  # Legacy releases have no feed.
            raise
    if len(raw)>32768:
        raise ValueError("oversized manifest")
    data = verified(raw)
    feed = ROOT/"latest.json"
    packages = ROOT/"packages"
    packages.mkdir(exist_ok=True)
    path = packages/(data["sha256"]+".zip")
    if feed.exists():
        old = verified(feed.read_bytes())
        if old == data and path.exists() and path.stat().st_size == data["size"]:
            return
        def version(item):
            return tuple(map(int,item["version"][1:].split(".")))
        if old != data and version(data) <= version(old):
            raise ValueError("refusing rollback or replacement")
    tag = data["version"]
    url = f"{BASE}/download/{tag}/HongHUD-D4-{tag}-test-windows-x64.zip"
    pending = packages/"incoming.tmp"
    try:
        digest = hashlib.sha256()
        with urlopen(url,timeout=60) as response, pending.open("wb") as out:
            while chunk := response.read(1024*1024):
                if out.tell()+len(chunk)>data["size"]:
                    raise ValueError("package too large")
                out.write(chunk)
                digest.update(chunk)
        if pending.stat().st_size != data["size"] or digest.hexdigest() != data["sha256"]:
            raise ValueError("package mismatch")
        pending.replace(path)
        temp = ROOT/"manifest.tmp"
        temp.write_bytes(raw)
        temp.replace(feed)
    finally:
        pending.unlink(missing_ok=True)


if __name__ == "__main__":
    with (ROOT/"sync.lock").open("a") as lock:
        fcntl.flock(lock,fcntl.LOCK_EX)
        sync(*sys.argv[1:])
