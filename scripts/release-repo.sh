#!/bin/zsh
set -uo pipefail

CHECKOUT="${1:-.}"
refs=( ${(f)"$(git -C "$CHECKOUT" for-each-ref --format='%(refname:strip=2)' 'refs/remotes/*/release' 2>/dev/null)"} )
remotes=( ${refs%/release} )
(( $#remotes )) || exit 0
remote=${remotes[1]}
(( ${remotes[(Ie)origin]} )) && remote=origin

url="$(git -C "$CHECKOUT" remote get-url "$remote" 2>/dev/null)" || exit 0
print -r -- "$url" | sed -nE 's#^(https://([^@/]+@)?|ssh://git@|git@)github\.com[:/]([^/]+/[^/]+)$#\3#p' | sed -E 's#\.git$##'
exit 0
