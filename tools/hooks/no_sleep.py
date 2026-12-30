#!/usr/bin/env python3
"""A Claude Code hook (`.claude/settings.json`, PreToolUse of Bash): refuses a
command that sleeps for more than `LIMIT_S`, and names `just wait` (ADR 0078).

In M28 the agents slept for 279 minutes, 56 to 122 of them after the job that
they waited for had ended. The rule in the task text alone did not work.
"""

import json
import re
import sys

LIMIT_S = 5.0

SLEEP = re.compile(
    r"(?:^|[;&|(){}\n`]|\b(?:do|then|else|time|exec|nohup|timeout(?:\s+-\S+)*(?:\s+[\d.]+[smhd]?)+)\b)"
    r"\s*(?:\w+=\S*\s+)*sleep((?:\s+[\d.]+[smhd]?)+|\s+infinity)"
)
"""A `sleep` where a shell reads a command."""

QUOTED = re.compile(r"'[^']*'|\"(?:\\.|[^\"\\])*\"", re.DOTALL)
SHELL = re.compile(r"\b(?:ba|da|z)?sh\s+(?:-\w+\s+)*-\w*c\s+(" + QUOTED.pattern + ")", re.DOTALL)
"""A shell with its command as an argument. All other quoted text is not a command."""

HEREDOC = re.compile(r"<<-?\s*(['\"]?)(\w+)\1[^\n]*\n.*?^\s*\2$", re.DOTALL | re.MULTILINE)
"""The text of a here-document: mostly a file that the command writes."""

UNITS = {"s": 1, "m": 60, "h": 3600, "d": 86400}

MESSAGE = """Do not wait with `sleep` (this command sleeps for more than 5 s).
- Start a long command with `just job NAME COMMAND...`: it returns when the command ends, or
  after 110 s.
- When it still runs, call `just wait NAME`: it returns at the moment the job ends, with the
  exit code and the failures.
- For a condition, poll with short sleeps:
  `timeout 100 bash -c 'until CONDITION; do sleep 1; done'`."""


def seconds(words: str) -> float:
    """The time of the arguments of one `sleep`."""
    total = 0.0
    for word in words.split():
        if word == "infinity":
            return float("inf")
        number, unit = (word[:-1], word[-1]) if word[-1] in UNITS else (word, "s")
        try:
            total += float(number) * UNITS[unit]
        except ValueError:
            return 0.0
    return total


def refused(command: str) -> bool:
    command = HEREDOC.sub("", command)
    inner = [match[1][1:-1] for match in SHELL.finditer(command)]
    outer = QUOTED.sub("''", command)
    return any(
        seconds(match[1]) > LIMIT_S for text in (outer, *inner) for match in SLEEP.finditer(text)
    )


def main() -> int:
    try:
        command = json.load(sys.stdin)["tool_input"]["command"]
    except (ValueError, KeyError, TypeError):
        return 0
    if isinstance(command, str) and refused(command):
        print(MESSAGE, file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
