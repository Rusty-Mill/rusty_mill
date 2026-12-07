#!/usr/bin/env bash
# Tests lel-orch-signing-key.sh in a throwaway directory. No real key or host file is touched.
set -uo pipefail

SCRIPT="$(cd "$(dirname "$0")" && pwd)/lel-orch-signing-key.sh"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
export LEL_ORCH_KEY_DIR="$WORK/keys" LEL_ORCH_JWKS_FILE="$WORK/gw/lel-orch.jwks.json"
failures=0
ok() { echo "ok   $1"; }
fail() { echo "FAIL $1"; failures=$((failures+1)); }
check() { if eval "$2"; then ok "$1"; else fail "$1"; fi; }

# The JWKS entry's public key, as SPKI DER (the fixed P-256 prefix, then 04 || x || y).
jwk_pubkey() { # jwk_pubkey <kid> <out.der>
    python3 -I - "$LEL_ORCH_JWKS_FILE" "$1" "$2" <<'PY'
import base64, json, sys
pad = lambda s: base64.urlsafe_b64decode(s + "=" * (-len(s) % 4))
key = next(k for k in json.load(open(sys.argv[1]))["keys"] if k["kid"] == sys.argv[2])
prefix = bytes.fromhex("3059301306072a8648ce3d020106082a8648ce3d030107034200")
open(sys.argv[3], "wb").write(prefix + b"\x04" + pad(key["x"]) + pad(key["y"]))
PY
}

bash "$SCRIPT" >/dev/null 2>&1; check "no kid is a usage error" '[[ $? == 2 ]]'
bash "$SCRIPT" 'bad/kid' >/dev/null 2>&1; check "a kid with / is refused" '[[ $? == 2 ]]'

bash "$SCRIPT" k1 >/dev/null; rc=$?
check "makes a key" '[[ $rc == 0 && -f $LEL_ORCH_KEY_DIR/k1.pem ]]'
check "key is 0600" '[[ $(stat -c %a "$LEL_ORCH_KEY_DIR/k1.pem") == 600 ]]'
check "key dir is 0700" '[[ $(stat -c %a "$LEL_ORCH_KEY_DIR") == 700 ]]'
check "key is PKCS#8 P-256" 'head -1 "$LEL_ORCH_KEY_DIR/k1.pem" | grep -qx -- "-----BEGIN PRIVATE KEY-----" &&
    openssl pkey -in "$LEL_ORCH_KEY_DIR/k1.pem" -noout -text 2>/dev/null | grep -q "NIST CURVE: P-256"'
check "jwks has an ES256 entry for k1" 'python3 -I -c "import json,sys; k=json.load(open(sys.argv[1]))[\"keys\"]; assert [(e[\"kid\"],e[\"alg\"],e[\"crv\"],e[\"kty\"]) for e in k]==[(\"k1\",\"ES256\",\"P-256\",\"EC\")]" "$LEL_ORCH_JWKS_FILE"'
check "jwks holds no private part" '! grep -q "\"d\"" "$LEL_ORCH_JWKS_FILE"'

# A signature by the key verifies with the JWKS entry: the entry is the key's public half.
echo payload >"$WORK/msg"
openssl dgst -sha256 -sign "$LEL_ORCH_KEY_DIR/k1.pem" -out "$WORK/sig" "$WORK/msg"
jwk_pubkey k1 "$WORK/k1.der"
check "jwks entry verifies the key's signature" \
    'openssl dgst -sha256 -verify "$WORK/k1.der" -keyform DER -signature "$WORK/sig" "$WORK/msg" >/dev/null 2>&1'

before="$(sha256sum "$LEL_ORCH_KEY_DIR/k1.pem")"
bash "$SCRIPT" k1 >/dev/null 2>&1; rc=$?
check "an existing kid is refused and kept" '[[ $rc == 1 && "$(sha256sum "$LEL_ORCH_KEY_DIR/k1.pem")" == "$before" ]]'

bash "$SCRIPT" k2 >/dev/null
check "rotation keeps the old entry beside the new" 'python3 -I -c "import json,sys; assert [e[\"kid\"] for e in json.load(open(sys.argv[1]))[\"keys\"]]==[\"k1\",\"k2\"]" "$LEL_ORCH_JWKS_FILE"'
jwk_pubkey k1 "$WORK/k1b.der"
check "the old entry is unchanged" 'cmp -s "$WORK/k1.der" "$WORK/k1b.der"'

echo "$failures failure(s)"
exit $(( failures > 0 ))
