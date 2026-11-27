#!/bin/bash
# Fails if what gets committed (everything committed is public) holds anything
# personal: home and drive paths, e-mail addresses, real Steam IDs, private IP
# addresses, hardware names, images other than the branding, and the terms in a
# private list kept out of git (SRL_PRIVATE_TERMS, default release/private-terms.txt:
# one term a line, # notes; names, user names, folder and machine names).
# Usage: release/privacy-scan.sh --tree     the files git would commit (./check.sh)
#        release/privacy-scan.sh --staged   the staged files (the pre-commit hook, release/hooks/)
#        release/privacy-scan.sh <folder>
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
arg=${1:?usage: $0 --tree | --staged | <folder>}
terms=${SRL_PRIVATE_TERMS:-$here/release/private-terms.txt}
found=$(mktemp)
copy=$(mktemp -d)
trap 'rm -rf "$found" "$copy"' EXIT
case "$arg" in
--staged) git -C "$here" checkout-index -a --prefix="$copy/"; dir=$copy ;;
--tree)
    (cd "$here" && git ls-files -z --cached --others --exclude-standard | while IFS= read -r -d '' f; do
        [ -f "$f" ] && mkdir -p "$copy/$(dirname "$f")" && cp "$f" "$copy/$f"
    done)
    dir=$copy ;;
*) dir=$arg ;;
esac
# Only the maintainer has the terms file; without it, the general patterns still run.
[ -f "$terms" ] || { echo "privacy-scan: note: no private terms file ($terms): general patterns only"; terms=/dev/null; }
cd "$dir"
fail=0
say() { echo "privacy-scan: $*"; fail=1; }

# Text files: general patterns. Written with [] so this file doesn't match itself.
general='/hom[e]/|/medi[a]/|/User[s]/|[A-Z]:\\User[s]|(^|[^A-Za-z])[D-Z]:\\[A-Za-z0-9_ .-]+\\|[A-Za-z0-9._%+-]+[@][A-Za-z0-9.-]+\.[a-z]{2,}|765611[0-9]{11}|STEAM_[01]:[01]:[0-9]{6,}|19[2]\.168\.|\b1[0]\.[0-9]+\.[0-9]+\.[0-9]+\b|Ryze[n]|\bRT[X] ?[0-9]|\bGT[X] ?[0-9]|\bi[3579]-[0-9]{4}|\bthe lea[d]([^-a-z]|$)|\blea[d].s\b'
# Matched against the line alone, never the file's name.
allowed='76561197960265728|76561197960265749|Jane Doe|bubulle@|fabian\+debian@|pce@users|zinosat@|src@users|lasse@e-types|noreply@|@example\.|www\.w3\.org'
while IFS= read -r -d '' f; do
    if grep -Iq . "$f"; then
        grep -n -i -E "$general" "$f" | grep -v -i -E "$allowed" | while IFS= read -r line; do echo "privacy-scan: $f:$line"; done
    fi
done < <(find . -type f -print0) > "$found" || true
if [ -s "$found" ]; then cat "$found"; fail=1; fi

# The private terms: text files as words, binaries for terms of 6 or more characters.
while IFS= read -r term; do
    term=${term%%#*}; term=$(echo "$term" | sed 's/[[:space:]]*$//; s/^[[:space:]]*//')
    [ -n "$term" ] || continue
    if grep -r -I -l -i -w -F -- "$term" . > /dev/null 2>&1; then
        say "a private term (line in $terms) is in: $(grep -r -I -l -i -w -F -- "$term" . | head -5 | tr '\n' ' ')"
    fi
    if [ ${#term} -ge 6 ] && grep -r -l -a -i -F -- "$term" . > /dev/null 2>&1; then
        say "a private term is in a file: $(grep -r -l -a -i -F -- "$term" . | head -5 | tr '\n' ' ')"
    fi
    # File and folder names too.
    if find . -iname "*$term*" | grep -q .; then say "a private term is in a file name: $(find . -iname "*$term*" | head -3 | tr '\n' ' ')"; fi
done < "$terms"

# Images, videos and recordings that aren't the branding.
find . -type f \( -iname '*.png' -o -iname '*.jpg' -o -iname '*.jpeg' -o -iname '*.gif' -o -iname '*.webp' -o -iname '*.bmp' -o -iname '*.mkv' -o -iname '*.mp4' -o -iname '*.dem' -o -iname '*.replay' -o -iname '*.mtv' -o -iname '*.wav' \) \
    -not -path './branding/*' | while read -r f; do echo "privacy-scan: media outside branding/: $f"; done | grep . && fail=1

if [ $fail -ne 0 ]; then echo "privacy-scan: NOT clean"; exit 1; fi
echo "privacy-scan: clean ($(find . -type f | wc -l) files)"
