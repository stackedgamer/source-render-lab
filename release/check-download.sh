#!/bin/bash
# Fails if a finished download (.zip or .tar.gz) holds anything that identifies the person or machine that built it:
# in any file, programs included, the home folder, user name, machine name, the project's and build folders' paths,
# git's e-mail, or a term in release/private-terms.txt; in the archive itself, owner names. The repository's address
# (SRL_GITHUB_REPO, for the update notice) is expected and allowed. Other machines' paths in bundled third-party files
# (ffmpeg, Metamod, SourceMod) are listed for a look, not failed. The package scripts run it on what they write.
# Usage: release/check-download.sh <download> [build folder...]
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
file=$(realpath "${1:?usage: $0 <download.zip|.tar.gz> [build folder...]}")
shift
terms=${SRL_PRIVATE_TERMS:-$here/release/private-terms.txt}
[ -f "$terms" ] || { echo "check-download: no private terms file ($terms); refusing to call a download clean"; exit 2; }
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail=0
bad() { echo "check-download: $*"; fail=1; }

# The archive's own records: tar keeps owner names, zip owner ids in extra fields.
case "$file" in
*.tar.gz)
    owners=$(tar -tvzf "$file" | awk '{print $2}' | sort -u | tr '\n' ' ')
    [ "$owners" = "0/0 " ] || bad "owners recorded in the archive: $owners"
    tar -xzf "$file" -C "$work" ;;
*.zip)
    zipinfo -v "$file" | grep -q -E "Unix UID/GID|0x7875" && bad "the zip records owner ids (zip -X)"
    unzip -q "$file" -d "$work" ;;
*) echo "check-download: $file is neither .zip nor .tar.gz"; exit 2 ;;
esac

# What identifies this person and machine; each searched in every file's raw bytes, case ignored.
needles=("$HOME" "$here" "$USER" "$(hostname)")
for d in "$@"; do needles+=("$(realpath "$d")"); done
email=$(git -C "$here" config user.email || true)
[ -n "$email" ] && needles+=("$email")
while IFS= read -r t; do
    t=${t%%#*}; t=$(echo "$t" | sed 's/[[:space:]]*$//; s/^[[:space:]]*//')
    [ -n "$t" ] && needles+=("$t")
done < "$terms"
repo=${SRL_GITHUB_REPO:-}
n=0
for needle in "${needles[@]}"; do
    n=$((n + 1))
    [ ${#needle} -ge 3 ] || continue
    if [ ${#needle} -ge 6 ]; then
        hits=$(grep -r -l -a -i -F -- "$needle" "$work" || true)
    else
        # Short ones (a user or machine name) turn up by chance in programs' bytes: whole words in text files,
        # and as a folder or an address's part anywhere.
        hits=$({ grep -r -l -I -i -w -F -- "$needle" "$work"
            grep -r -l -a -i -F -e "/$needle/" -e "\\$needle\\" -e "$needle@" -e "@$needle" "$work"; } | sort -u || true)
    fi
    [ -n "$hits" ] || continue
    # The repository's address is meant to be there (the update notice); only other uses of a term count.
    if [ -n "$repo" ]; then
        hits=$(while IFS= read -r f; do
            grep -a -i -o -F -- "$needle" "$f" | wc -l | { read -r all
                inrepo=$(grep -a -i -o -F -- "$repo" "$f" | wc -l)
                if [ "$all" -gt "$inrepo" ]; then echo "$f"; fi; }
        done <<< "$hits")
    fi
    [ -z "$hits" ] || bad "identifying text (check #$n: a path, the machine, an e-mail or a private term) in: $(echo "$hits" | sed "s#$work/##" | head -5 | tr '\n' ' ')"
done

# Other machines' paths, for a look: our own files must have none. Written with [] so the privacy scan passes this file.
others=$(grep -r -l -a -E '/hom[e]/[a-z]|/User[s]/[A-Za-z]|[A-Z]:\\User[s]\\' "$work" | sed "s#$work/##" || true)
ours=$(echo "$others" | grep -v -E '/ffmpeg/|/addons/(metamod|sourcemod)/' || true)
[ -z "$ours" ] || bad "home folder paths in our own files: $(echo "$ours" | head -5 | tr '\n' ' ')"
[ -z "$others" ] || echo "check-download: note: third-party files hold their own builders' paths: $(echo "$others" | grep -c .) files"

[ $fail -eq 0 ] || { echo "check-download: NOT clean: $file"; exit 1; }
echo "check-download: clean ($(find "$work" -type f | wc -l) files): $file"
