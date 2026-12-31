#!/usr/bin/env bash
# What does Git promise a store of handoffs? The answers are in docs/research/2026-12-30-git-as-a-store.md.
# It only touches a new directory in the temporary one, and removes that at its end.
set -u
W=$(mktemp -d); trap 'chmod -R u+w "$W" && rm -r "$W"' EXIT; cd "$W" || exit 1
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null GIT_NO_REPLACE_OBJECTS=1
export GIT_AUTHOR_NAME=ono-handoff GIT_AUTHOR_EMAIL= GIT_COMMITTER_NAME=ono-handoff GIT_COMMITTER_EMAIL= GIT_AUTHOR_DATE="@0 +0000" GIT_COMMITTER_DATE="@0 +0000"
git init -q --bare s.git; g() { git --git-dir=s.git "$@"; }
Z=0000000000000000000000000000000000000000
mk() { b=$(printf '%s' "$1" | g hash-object -w --stdin); t=$(printf '100644 blob %s\trecord.json\n' $b | g mktree); shift; g commit-tree $t "$@" </dev/null; }
echo "format $(g rev-parse --show-ref-format 2>&1) $(g rev-parse --show-object-format)"
A=$(mk one); A2=$(mk one); echo "deterministic: $([ $A = $A2 ] && echo yes)"
R=refs/ono-handoff/v1/p%2e0/x
g update-ref --no-deref $R $A $Z; echo "create: $?"
B=$(mk other); g update-ref --no-deref $R $B $Z; echo "create again: $?"
C=$(mk two -p $A); D=$(mk three -p $A)
g update-ref --no-deref $R $C $A; echo "advance: $?"
g update-ref --no-deref $R $D $A; echo "stale advance: $?"
g update-ref --no-deref $R $C $A; echo "same value, stale: $?"
g update-ref --no-deref $R $C $C; echo "no-op at tip: $?"
echo "--- names"
for n in 'a:b' 'a..b' 'a.lock' '.a' 'a%3ab' 'A'; do g check-ref-format "refs/x/$n" && echo "ok $n" || echo "refused $n"; done
g update-ref refs/case/Task $A $Z; g update-ref refs/case/task $B $Z; echo "case twin create: $?"
g update-ref -d refs/case/Task 2>/dev/null
echo "--- killed while prepared, then a retry"
mkdir hooks; printf '#!/bin/sh\n[ "$1" = "$KILL_AT" ] && kill -9 $PPID\ncat >/dev/null\nexit 0\n' > hooks/reference-transaction; chmod +x hooks/reference-transaction
for at in prepared committed; do
 r=refs/ono-handoff/v1/p/kill-$at
 KILL_AT=$at g -c core.hooksPath="$W/hooks" update-ref --no-deref $r $A $Z; echo "$at: exit $?; value $(g rev-parse -q --verify $r || echo none); locks: $(cd s.git; find . -name '*.lock' | tr '\n' ' ')"
 g update-ref --no-deref $r $A $Z; echo "  retry: $?"
done
g update-ref --no-deref refs/ono-handoff/v1/p/beside $A $Z; echo "another task beside a stale lock: $?"
echo "--- broken refs, listed"
echo garbage > s.git/refs/ono-handoff/v1/p/garbage; : > s.git/refs/ono-handoff/v1/p/empty
echo 1234567890123456789012345678901234567890 > s.git/refs/ono-handoff/v1/p/dangling
g symbolic-ref refs/ono-handoff/v1/p/sym $R
echo "[for-each-ref oid]"; g for-each-ref --format='%(refname) %(objectname) %(symref)' refs/ono-handoff/v1/; echo "exit $?"
echo "[show-ref]"; g show-ref; echo "exit $?"
echo "[refs verify]"; g refs verify; echo "exit $?"
echo "--- create over a ref that cannot be read"
for n in garbage empty; do
  echo "$n: rev-parse says $(g rev-parse -q --verify refs/ono-handoff/v1/p/$n 2>/dev/null || echo "nothing, exit $?")"
  g update-ref --no-deref refs/ono-handoff/v1/p/$n $A $Z; echo "  create: exit $?; the file has $(cat s.git/refs/ono-handoff/v1/p/$n)"
done
echo "--- corrupt objects"
rm s.git/refs/ono-handoff/v1/p/{garbage,empty,dangling}
f() { echo s.git/objects/${1:0:2}/${1:2}; }
E=$(mk four); g update-ref refs/ono-handoff/v1/p/swapped $E $Z; eb=$(g rev-parse $E:record.json); xb=$(printf other | g hash-object --stdin)
chmod u+w $(f $eb); cp $(f $xb) $(f $eb)
echo "cat-file of a swapped blob: $(g cat-file blob $eb) exit $?"
g rev-list --objects --verify-objects $E; echo "verify-objects: $?"
g rev-list --objects --verify-objects $C >/dev/null; echo "verify healthy: $?"
rm -f $(f $eb); g rev-list --objects --verify-objects $E >/dev/null; echo "verify with a missing blob: $?"
echo "--- symref update"; g update-ref --no-deref refs/ono-handoff/v1/p/sym $D $C; echo "no-deref on a symref: $?; target $(g rev-parse $R | cut -c1-8) sym $(g rev-parse refs/ono-handoff/v1/p/sym| cut -c1-8) D ${D:0:8}"
echo "--- race of 8"; for k in 1 2 3 4 5 6 7 8; do ( c=$(mk race$k); g update-ref --no-deref refs/ono-handoff/v1/p/race $c $Z 2>/dev/null && echo "won $k" ) & done; wait
echo "--- how often it syncs: one object, then one ref"
n=0
syncs() { # what to call it, then the settings
  local name=$1; shift; n=$((n + 1))
  local o; o=$(printf 'synced %s' $n | GIT_TRACE2_EVENT="$W/trace" g "$@" hash-object -w --stdin); GIT_TRACE2_EVENT="$W/trace" g "$@" update-ref refs/ono-handoff/v1/p/synced-$n $A $Z
  echo "$name: $(grep -o '"category":"fsync","name":"[a-z-]*","count":[0-9]*' trace | sed 's/.*"name":"//; s/","count":/ /' | tr '\n' ';')"; rm trace
}
syncs "by default"
syncs "core.fsync=all" -c core.fsync=all
syncs "and core.fsyncMethod=fsync" -c core.fsync=all -c core.fsyncMethod=fsync
g config core.fsync none; g config core.fsyncMethod writeout-only
syncs "the repository says none"
syncs "the repository says none, and -c says all" -c core.fsync=all -c core.fsyncMethod=fsync
GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=core.fsync GIT_CONFIG_VALUE_0=none syncs "the environment says none, and -c says all" -c core.fsync=all -c core.fsyncMethod=fsync
echo "--- the environment leads elsewhere"
mkdir elsewhere; o=$(printf 'elsewhere' | GIT_OBJECT_DIRECTORY="$W/elsewhere" g hash-object -w --stdin)
echo "with GIT_OBJECT_DIRECTORY, the store has the object: $(g cat-file -e $o 2>/dev/null && echo yes || echo no)"
printf '#!/bin/sh\nexit 1\n' > hooks/reference-transaction
GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=core.hooksPath GIT_CONFIG_VALUE_0="$W/hooks" g update-ref refs/ono-handoff/v1/p/hooked $A $Z 2>/dev/null; echo "with a hook from the environment: exit $?"
GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=core.hooksPath GIT_CONFIG_VALUE_0="$W/hooks" g -c core.hooksPath=/dev/null update-ref refs/ono-handoff/v1/p/hooked $A $Z; echo "and with -c core.hooksPath=/dev/null: exit $?"
echo "--- which question notices which swapped object"
g update-ref -d refs/ono-handoff/v1/p/swapped
P=$(mk first); Q=$(mk second -p $P); O=$(mk unrelated); g update-ref refs/ono-handoff/v1/p/chain $Q $Z
for of in "$P" "$P^{tree}" "$P:record.json"; do
  id=$(g rev-parse "$of"); other=$(g rev-parse "${of/$P/$O}"); file=$(f $id); chmod u+w $file; cp $file kept; cp $(f $other) $file
  said=$(g rev-list --objects --verify-objects $Q 2>&1 >/dev/null); code=$?
  named=$(printf '%s\n' $Q $Q^{tree} $Q:record.json $P $id | sort -u | g rev-list --no-walk --objects --verify-objects --stdin 2>&1 >/dev/null); named_code=$?
  echo "$(g cat-file -t $other) of the first commit: from the tip exit $code, $(echo "$said" | grep -c .) lines; each by its name exit $named_code, $(echo "$named" | grep -o 'hash mismatch\|bad object' | sort -u | tr '\n' ';')"
  cp kept $file
done
echo "--- cat-file --batch and an object that is damaged"
id=$(g rev-parse $P:record.json); file=$(f $id); cp $file kept
ask() { local out; out=$(echo $id | g cat-file --batch 2>said); echo "$1: exit $?, $(echo "$out" | head -1 | sed "s/$id/<id>/"); on stderr: $(head -1 said | sed "s/$id/<id>/g; s|$W/||g" | cut -c1-90)"; }
rm -f $file; ask "no file"
: > $file; ask "an empty file"
echo junk > $file; ask "junk"
cp kept $file
echo "--- what makes a history look shorter"
echo "whole: $(g rev-list --count $Q)"
echo $Q > s.git/shallow; echo "with shallow: rev-list $(g rev-list --count $Q), parents by cat-file $(g cat-file commit $Q | grep -c ^parent)"; rm s.git/shallow
mkdir -p s.git/info; echo $Q > s.git/info/grafts; echo "with grafts: rev-list $(g rev-list --count $Q 2>/dev/null), parents by cat-file $(g cat-file commit $Q | grep -c ^parent)"; rm s.git/info/grafts
echo "--- an older value is packed, and the file with the later one cannot be reached"
X=refs/ono-handoff/v1/q/x; at=s.git/$X; dir=s.git/refs/ono-handoff/v1/q
g update-ref $X $P $Z; g pack-refs --all 2>/dev/null; g update-ref $X $Q $P
says() { local v; v=$(g for-each-ref --format='%(objectname)' $X 2>said); echo "$1: exit $?, the $(case $v in $P) echo older;; $Q) echo later;; *) echo "none, $v";; esac) one, and $(grep -c . said) lines on stderr"; }
says "as it was"
mv $at kept-ref; ln -s nowhere $at; says "a link to nowhere"; rm $at
mkfifo $at; says "a pipe"; perl -e 'alarm 2; exec @ARGV' git --git-dir=s.git show-ref --exists $X 2>/dev/null; echo "  show-ref --exists: exit $? (142 is a limit of two seconds)"; rm $at; mv kept-ref $at
mv $dir kept-dir; ln -s nowhere $dir; says "its directory is a link to nowhere"; rm $dir
echo > $dir; says "its directory is a file"; rm $dir; mv kept-dir $dir
for mode in 000 300; do chmod $mode $dir; says "its directory has mode $mode"; chmod 755 $dir; done
ln -s .. $dir/loop; echo "with a link to the directory above: for-each-ref lists $(g for-each-ref --format='%(refname)' refs/ono-handoff/v1/ 2>/dev/null | grep -c /loop/) names behind it"; rm $dir/loop
echo "--- a ref is only packed, and the list of packed refs is not as git wrote it"
list=s.git/packed-refs; g pack-refs --all 2>/dev/null; rm -f $at
limited() { perl -e 'alarm 2; exec @ARGV' git --git-dir=s.git "$@"; }
tells() { local v c e; v=$(limited for-each-ref --format='%(objectname)' $X 2>/dev/null); c=$?; limited show-ref --exists $X >/dev/null 2>&1; e=$?; echo "$1: for-each-ref exit $c, $([ "$v" = $Q ] && echo "the ref" || echo nothing); show-ref --exists exit $e"; }
tells "as it was"; mv $list kept-list
tells "no list"
ln -s nowhere $list; tells "a link to nowhere"; rm $list
: > $list; tells "nothing in it"; rm $list
mkfifo $list; tells "a pipe (142 is a limit of two seconds)" 2>/dev/null; rm $list
mkdir $list; tells "a directory"; rmdir $list
cp kept-list $list; chmod 000 $list; tells "one that cannot be read"; rm -f $list
head -1 kept-list > $list; tells "only its first line"; rm $list
mv kept-list $list
git init -q --bare e.git; git --git-dir=e.git pack-refs --all; echo "with no ref to pack, git writes: $(cat e.git/packed-refs)"
echo "--- refs that for-each-ref leaves out without a word"
g update-ref refs/ono-handoff/v1/hidden/x $A $Z; g symbolic-ref refs/ono-handoff/v1/p/nowhere refs/ono-handoff/v1/p/none; ln -s gone s.git/refs/ono-handoff/v1/p/link
chmod 000 s.git/refs/ono-handoff/v1/hidden
listed=$(g for-each-ref --format='%(refname)' refs/ono-handoff/v1/ 2>said); echo "exit $?; of hidden/x, p/nowhere and p/link it lists $(echo "$listed" | grep -c 'hidden/x\|p/nowhere\|p/link'), and it says: $(grep -c . said) lines"
echo "refs verify: $(g refs verify 2>&1 | grep -c 'hidden') lines about the directory"
chmod 755 s.git/refs/ono-handoff/v1/hidden
echo "--- show-ref --exists"
: > s.git/refs/ono-handoff/v1/p/empty; : > s.git/refs/ono-handoff/v1/p/only.lock
for n in chain nowhere empty link none only; do g show-ref --exists refs/ono-handoff/v1/p/$n 2>said; echo "$n: exit $?, $(head -1 said)"; done
g pack-refs --all 2>/dev/null; echo "no line of such a file" >> s.git/packed-refs; g show-ref --exists refs/ono-handoff/v1/p/none 2>said; echo "with a damaged packed-refs: exit $?"
