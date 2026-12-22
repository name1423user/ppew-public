# PR の CI を見張る。GitHub の Mac の空き待ちの打ち切りだけ、3回までやり直す
R=name1423user/ppew-public; P=$1
for n in 1 2 3 4; do
  sleep 30; gh pr checks $P -R $R --watch -i 60 >/dev/null 2>&1
  [ "$(gh pr view $P -R $R --json state -q .state)" = MERGED ] && break
  L=$(gh pr checks $P -R $R | grep '^macos'); echo "$L" | grep -q fail || break
  J=$(echo "$L" | grep -oE 'job/[0-9]+' | cut -d/ -f2); W=$(echo "$L" | grep -oE 'runs/[0-9]+' | cut -d/ -f2)
  gh api repos/$R/check-runs/$J/annotations -q '.[].message' | grep -q 'not acquired by Runner' || { echo "本当の失敗 job=$J"; break; }
  [ $n = 4 ] && { echo "空き待ちの打ち切りが続く"; break; }
  echo "空き待ちの打ち切り。やり直す"; gh run rerun $W -R $R --failed; sleep 30
done
sleep 15; gh pr checks $P -R $R | cut -f1-3; gh pr view $P -R $R --json state,mergedAt -q '[.state,.mergedAt]|@tsv'; date
