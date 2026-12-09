#!/bin/bash
# tools/check-secrets.sh [PATH...]: exit 1 if a secret, or something shaped like one, is in the repo,
# in a mounted image, or in the build output of services/iskra-ai-plus. It prints where (file:line)
# and the kind, and only the first 6 characters of a match, never a whole secret.
#
#   tools/check-secrets.sh                  the repo, and the service's build output if there is one
#   tools/check-secrets.sh /mnt/image-root  a mounted image (read-only): has etc/os-release
#   tools/check-secrets.sh target/release   a build output folder
#
# Three kinds of place, three strictnesses:
#  - the repo may hold obviously fake test values (they say "test", "not-a-key", "example" ...);
#    nothing else that looks like a key;
#  - an image or a build output holds NO secret and NO fake test value: any hit fails. An image is
#    only searched where users and Iskra put files (home, root, etc, usr/local, opt, srv, var/lib):
#    the distro's own files (certificates, test data) are not ours to judge.
set -u
here=$(cd "$(dirname "$0")/.." && pwd)
if [ $# -eq 0 ]; then
    set -- "$here"
    for d in /home/mattryznar/arch/buildroot/var/tmp/plus-target/release "$here/services/iskra-ai-plus/target/release"; do
        [ -d "$d" ] && set -- "$@" "$d"
    done
fi

# kind|extended regex
patterns=(
  'provider key|sk-[A-Za-z0-9_-]{16,}'
  'Anthropic key|sk-ant-[A-Za-z0-9_-]{8,}'
  'live payment key|(pk|sk|rk)_live_[A-Za-z0-9]+'
  'webhook secret|whsec_[A-Za-z0-9+/=_-]{8,}'
  'AI Plus token|ipl_[0-9a-f]{64}'
  'bearer token|Bearer [A-Za-z0-9._~+/=-]{20,}'
  'private key|-----BEGIN [A-Z ]*PRIVATE KEY-----'
)
# The fake values of the tests (services/iskra-ai-plus/tests, apps/iskra-ai/tests). They belong in
# test files only: finding one in an image or a build output means test code or data got shipped.
fakes=(sk-test-not-a-key sk-test-upstream-key-not-real-0001 sk-test-mistral-key-not-real-0002 whsec-test-not-a-secret ipl_test-not-a-token)
# Allowed in the repo: values that say they are fake, and placeholders.
allow='test|not-a-key|not-real|not-a-token|not-a-secret|fake|example|placeholder|xxxx|YOUR_|<[a-z -]+>|\$\{?[A-Za-z_]+\}?'
skip=(--exclude-dir=.git --exclude-dir=node_modules --exclude-dir=target --exclude=check-secrets.sh)
# Cargo's own folders: test executables and caches. The program itself is at the top.
cargo_skip=(--exclude-dir=deps --exclude-dir=incremental --exclude-dir=build --exclude-dir=.fingerprint --exclude-dir=examples)

hits=0
report() { printf 'SECRET? %s: %s:%s: %.6s…\n' "$1" "$2" "$3" "$4"; hits=$((hits + 1)); }

# grep over a place. The repo is its tracked and not-ignored files only (no build output, no images).
search() { # search PATH grep-args...
    local path=$1; shift
    if [ "$path" = "$here" ]; then
        (cd "$here" && git -c safe.directory='*' ls-files -z --cached --others --exclude-standard | grep -zv '^tools/check-secrets.sh$' | xargs -0 grep -aoHnE "$@" 2>/dev/null)
    else
        grep -aroHnE "${skip[@]}" "$@" "$path" 2>/dev/null
    fi
}

scan() { # scan PATH strict(0|1) [extra grep args]
    local path=$1 strict=$2; shift 2
    local entry kind re file line match
    for entry in "${patterns[@]}"; do
        kind=${entry%%|*}; re=${entry#*|}
        while IFS=: read -r file line match; do
            [ -z "${file:-}" ] && continue
            [ "$strict" = 0 ] && printf '%s' "$match" | grep -Eqi "$allow" && continue
            report "$kind" "$file" "$line" "$match"
        done < <(search "$path" "$@" -e "$re" | head -100)
    done
    if [ "$strict" = 1 ]; then
        local f
        for f in "${fakes[@]}"; do
            while IFS= read -r file; do report "fake test value" "$file" 0 "$f"; done < <(grep -raFl "${skip[@]}" "$@" -e "$f" "$path" 2>/dev/null | head -20)
        done
    fi
}

for root in "$@"; do
    if [ ! -e "$root" ]; then echo "check-secrets: $root: not found" >&2; exit 2; fi
    if [ "$(cd "$root" 2>/dev/null && pwd)" = "$here" ]; then
        scan "$root" 0
    elif [ -e "$root/etc/os-release" ]; then
        for sub in home root etc usr/local opt srv var/lib; do [ -d "$root/$sub" ] && scan "$root/$sub" 1; done
    else
        scan "$root" 1 "${cargo_skip[@]}"
    fi
done

if [ "$hits" -gt 0 ]; then
    echo "check-secrets: $hits possible secret(s) found." >&2
    exit 1
fi
echo "check-secrets: clean ($*)"
