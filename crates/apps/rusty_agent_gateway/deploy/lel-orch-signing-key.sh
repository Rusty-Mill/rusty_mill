#!/usr/bin/env bash
# Makes orch's builder-token signing key and publishes its public half to the gateway (#1412).
#
# Usage: lel-orch-signing-key.sh KID
#
# Writes a P-256 PKCS#8 private key to KEY_DIR/KID.pem (mode 0600, directory 0700), the form
# `rusty_orch builder run --token-key` reads (orch-token `SigningKey::from_pem`), and adds its
# public key as an ES256 entry with that kid to the gateway's JWKS file, which the
# claude-messages route's jwtAuth checks builder tokens against. An existing key with that kid
# is never overwritten. Existing JWKS entries are kept, so a new kid can sit beside the old one
# while tokens signed with the old one expire (rotation, 726-sandbox-design §2 "Keys").
# The gateway reads a file JWKS once at startup: restart it after adding a key.
set -euo pipefail

KID="${1:-}"
KEY_DIR="${LEL_ORCH_KEY_DIR:-${HOME}/.config/lel-orch/keys}"
JWKS_FILE="${LEL_ORCH_JWKS_FILE:-${HOME}/.config/rusty-agent-gateway/lel-orch.jwks.json}"

if [[ ! "$KID" =~ ^[A-Za-z0-9._-]{1,64}$ ]]; then
    echo "usage: $0 KID   (1-64 of A-Z a-z 0-9 . _ -)" >&2
    exit 2
fi
KEY="${KEY_DIR}/${KID}.pem"
if [[ -e "$KEY" ]]; then
    echo "refused: ${KEY} already exists; pick a new kid to rotate" >&2
    exit 1
fi

umask 077
mkdir -p "$KEY_DIR"
chmod 0700 "$KEY_DIR"
openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 -out "${KEY}.tmp" 2>/dev/null
mv "${KEY}.tmp" "$KEY"

# The public key's DER ends with the uncompressed point 0x04 || x || y (32 bytes each).
point_hex="$(openssl pkey -in "$KEY" -pubout -outform DER | tail -c 64 | od -An -v -tx1 | tr -d ' \n')"

mkdir -p "$(dirname "$JWKS_FILE")"
python3 -I - "$JWKS_FILE" "$KID" "$point_hex" <<'PY'
import base64, json, os, sys

path, kid, point = sys.argv[1], sys.argv[2], bytes.fromhex(sys.argv[3])
b64 = lambda b: base64.urlsafe_b64encode(b).rstrip(b"=").decode()
try:
    with open(path, encoding="utf-8") as f:
        jwks = json.load(f)
except FileNotFoundError:
    jwks = {"keys": []}
keys = [k for k in jwks.get("keys", []) if k.get("kid") != kid]
keys.append({"kty": "EC", "crv": "P-256", "use": "sig", "alg": "ES256", "kid": kid,
             "x": b64(point[:32]), "y": b64(point[32:])})
tmp = path + ".tmp"
with open(tmp, "w", encoding="utf-8") as f:
    json.dump({"keys": keys}, f, indent=2)
    f.write("\n")
os.chmod(tmp, 0o644)
os.replace(tmp, path)
PY

echo "key: ${KEY}"
echo "jwks: ${JWKS_FILE} (kid ${KID}); restart the gateway to load it"
