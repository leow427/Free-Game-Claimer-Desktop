#!/bin/bash
# Keeps a session from ending with code that scripts/check.sh has not passed. .claude/settings.json runs it on
# SessionStart, PostToolUse and Stop. Hooks run outside the sandbox, so it only compares fingerprints and never runs
# code of the project. What it saves is in ~/.claude/check-state/, by working tree and session.
set -euo pipefail

sending_back=
# A command that fails may exit with 2, which on Stop would send Claude back.
trap 'code=$?; if [ "$code" != 0 ] && [ -z "$sending_back" ]; then echo "The check hook broke, so nothing was checked: .claude/hooks/checks.sh" >&2; exit 1; fi' EXIT

input=$(cat)
field() { jq -r "$1 // empty" <<<"$input"; }
# -e fails on input that is empty or not what Claude Code sends.
session=$(jq -er .session_id <<<"$input")

# Where Claude works now, which need not be where the session began. From upstream/ this is FGCD's tree too.
tree=$(git -C "$(field .cwd)" rev-parse --show-superproject-working-tree --show-toplevel 2>/dev/null | head -n 1) || true
# Not FGCD, or a branch from before the checks.
[ -f "$tree/scripts/check.sh" ] || exit 0

state="$HOME/.claude/check-state/${tree//\//-}/$session"
mkdir -p "$state"
current=$(bash "$(dirname "$0")/fingerprint.sh" "$tree")

event=$(field .hook_event_name)
case $event in
SessionStart | PostToolUse)
    # Also after a tool call: a session can move to another working tree, and one can be older than this hook. Uncommitted
    # changes may then be its own already, so no code counts as the start.
    if [ ! -f "$state/start" ]; then
        if [ "$event" = PostToolUse ] && [ -n "$(git -C "$tree" -c core.fsmonitor=false status --porcelain --ignore-submodules=dirty)" ]; then
            echo unknown
        else
            echo "$current"
        fi >"$state/start"
    fi
    # A check that reaches its timeout goes on in the background, and its call still counts as a success. check.sh prints
    # the fingerprint it checked: the code may have changed since.
    if jq -e --arg current "$current" '.tool_name == "Bash" and .tool_input.command == "bash scripts/check.sh"
        and (.tool_input.run_in_background or .tool_response.backgroundTaskId or .tool_response.interrupted | not)
        and (.tool_response.stdout | contains($current))' <<<"$input" >/dev/null; then
        echo "$current" >>"$state/passed"
        rm -f "$state/sent-back"
    fi
    ;;
Stop)
    if grep -qxF "$current" "$state/start" "$state/passed" 2>/dev/null; then exit 0; fi
    # They report back when they are done, and then Stop runs again.
    [ -z "$(field '.background_tasks[]? | select(.type == "subagent" or .type == "workflow") | .id')" ] || exit 0

    # shortcut: a subagent's report and another session's message have a new id too and also start the count again,
    # until Claude Code tells hooks who wrote a prompt.
    prompt=$(field .prompt_id)
    count=0
    if [ -f "$state/sent-back" ]; then
        read -r last_count last_prompt <"$state/sent-back"
        [ "$last_prompt" != "$prompt" ] || count=$last_count
    fi
    if [ "$count" -ge 3 ]; then
        echo '{"systemMessage": "THE CHECKS HAVE NOT PASSED. Claude was sent back 3 times and stopped anyway. Do not build, merge or release this code before `bash scripts/check.sh` passes."}'
        exit 0
    fi
    count=$((count + 1))
    echo "$count $prompt" >"$state/sent-back"
    sending_back=1
    {
        echo "The code in $tree changed and has not passed the checks (sent back $count of 3)."
        echo "Run \`bash scripts/check.sh\` there in the foreground, with a timeout of 600000 ms. It counts only as the whole command, so cd in a call of its own if you are elsewhere."
        echo "Fix what fails; never weaken a test. If another session made the change, leave it alone and tell the user instead."
        [ "$count" -lt 3 ] || echo "This was the last time. If the checks still fail, tell the user plainly that they have not passed."
    } >&2
    exit 2
    ;;
esac
