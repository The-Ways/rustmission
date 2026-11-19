#!/usr/bin/env python3
"""check_pr_body.py - refuse a pull request whose body is not the shared template.

GitHub's `.github/pull_request_template.md` only pre-fills the web form. A PR
opened with `gh pr create --body "..."`, through the REST API, or by an agent
that supplies its own body arrives with nothing of the template at all - and
that is exactly how a "why", a "what changed" and an honest proof checklist go
missing. This script is the part a workflow can call, so the requirement is a
status check that branch protection can require rather than a form default
anyone can skip.

    python3 scripts/check_pr_body.py --body pr-body.md
    python3 scripts/check_pr_body.py --body-text "$(gh pr view --json body --jq .body)"
    cat pr-body.md | python3 scripts/check_pr_body.py --body-stdin

Exit 0 when the body carries the template; exit 1 with the template printed
when it does not.

What is required is deliberately the *shape*, not the prose: the three section
headings and the four proof checkboxes. The template's own header comment tells
repos to add repo-specific items after "Validation and proof" rather than
reword the shared sections, so anything extra is accepted, and the placeholder
lines ("What problem does this solve?") are not required to survive - a body
that answers the question is the point.

The default template path is read from the repository the script ships in, so a
repository that never got the template fails closed instead of reporting green.
"""
from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path
from typing import List, Optional, Sequence, Tuple

DEFAULT_TEMPLATE = Path(".github") / "pull_request_template.md"

# The sections a review depends on, in the order the template presents them.
REQUIRED_HEADINGS: Tuple[str, ...] = ("Why", "What changed", "Validation and proof")

# The proof checklist, matched on its label rather than its exact sentence so a
# repo may append to an item without breaking the check. Each entry is the
# display name and a regex: a match against any checkbox label satisfies it.
REQUIRED_CHECKBOXES: Tuple[Tuple[str, str], ...] = (
    ("Focused tests pass", r"focused tests? pass"),
    ("Existing control behavior is covered", r"existing control behaviou?r is covered"),
    ("UI proof is attached when relevant", r"ui proof is attached when relevant"),
    (
        "A fresh reviewer or agent reviewed the diff",
        r"a fresh reviewer or agent reviewed the diff",
    ),
)

# A heading is "#".."######" plus a title on its own line. The title must match
# exactly, so an unrelated "## Why not" does not satisfy the "Why" requirement,
# and a nested "###" addition is still a heading the body may carry.
HEADING_RE = re.compile(r"^\s{0,3}#{1,6}\s+(?P<title>.+?)\s*$")
CHECKBOX_RE = re.compile(r"^\s*[-*]\s*\[(?P<mark>[ xX])\]\s*(?P<label>.*?)\s*$")


class BodyError(Exception):
    """The body does not carry the template, with a reason fit for a log."""


def normalise(text: str) -> str:
    """One form for matching: no BOM, no CR, no trailing blank space."""
    if text.startswith("\ufeff"):
        text = text[1:]
    return "\n".join(line.replace("\r", "").rstrip() for line in text.split("\n"))


def headings(body: str) -> List[str]:
    found: List[str] = []
    for line in body.split("\n"):
        match = HEADING_RE.match(line)
        if match:
            found.append(match.group("title").strip())
    return found


def checkbox_labels(body: str) -> List[str]:
    labels: List[str] = []
    for line in body.split("\n"):
        match = CHECKBOX_RE.match(line)
        if match:
            labels.append(match.group("label"))
    return labels


def read_template(template: Path) -> str:
    try:
        return normalise(template.read_text(encoding="utf-8"))
    except OSError as exc:
        raise BodyError(
            "cannot read the pull request template at {}\n"
            "    A missing template is a failure rather than a free pass: the\n"
            "    template is the source of truth for the required body. {}"
            .format(template, exc.strerror or exc)
        )
    except UnicodeDecodeError as exc:
        raise BodyError(
            "the pull request template at {} is not valid UTF-8: {}".format(template, exc)
        )


def check(body: str, template: str) -> None:
    """Raise BodyError naming the first requirement the body does not meet."""
    found = [heading.casefold() for heading in headings(body)]

    for required in REQUIRED_HEADINGS:
        if required.casefold() not in found:
            raise BodyError(
                "the pull request body has no '## {}' section.\n\n{}"
                .format(required, template)
            )

    labels = [label.casefold() for label in checkbox_labels(body)]
    for display, pattern in REQUIRED_CHECKBOXES:
        wanted = re.compile(pattern)
        if not any(wanted.search(label) for label in labels):
            raise BodyError(
                "the pull request body is missing the '- [ ] {}' item from the\n"
                "proof checklist.\n\n{}".format(display, template)
            )


def read_body(args: argparse.Namespace) -> str:
    if args.body_text is not None:
        return args.body_text
    if args.body is not None:
        try:
            return args.body.read_text(encoding="utf-8")
        except OSError as exc:
            raise BodyError(
                "cannot read the pull request body from {}: {}"
                .format(args.body, exc.strerror or exc)
            )
    try:
        return sys.stdin.read()
    except (OSError, UnicodeDecodeError) as exc:
        raise BodyError("cannot read the pull request body from stdin: {}".format(exc))


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="check_pr_body.py",
        description=(
            "Check a pull request body carries the shared template: the Why, "
            "What changed and Validation and proof sections, with the four proof "
            "checkboxes. Exit 1 and print the template when it does not."
        ),
        epilog=(
            "examples:\n"
            "  %(prog)s --body pr-body.md\n"
            "  %(prog)s --body-text \"$(gh pr view --json body --jq .body)\"\n"
            "  cat pr-body.md | %(prog)s --body-stdin\n"
        ),
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument(
        "--body", type=Path, default=None, metavar="PATH", help="file holding the PR body"
    )
    parser.add_argument("--body-text", default=None, metavar="TEXT", help="the PR body itself")
    parser.add_argument(
        "--body-stdin",
        action="store_true",
        help=(
            "read the PR body from stdin (the default when neither --body nor "
            "--body-text is given)"
        ),
    )
    parser.add_argument(
        "--template",
        type=Path,
        default=None,
        metavar="PATH",
        help="template to check against (default: .github/pull_request_template.md)",
    )
    parser.add_argument(
        "--repo-root",
        type=Path,
        default=None,
        metavar="DIR",
        help="repo to resolve the default template path against (default: this script's repo)",
    )
    return parser


def resolve_template(args: argparse.Namespace) -> Path:
    if args.template is not None:
        return args.template
    root = args.repo_root
    if root is None:
        # scripts/check_pr_body.py -> the repository it ships in. A checker run
        # from elsewhere still finds its own template, which is the copy whose
        # wording the workflow enforces.
        root = Path(__file__).resolve().parent.parent
    return root / DEFAULT_TEMPLATE


def main(argv: Optional[Sequence[str]] = None) -> int:
    parser = build_parser()
    args = parser.parse_args(list(argv) if argv is not None else None)
    try:
        template = read_template(resolve_template(args))
        check(normalise(read_body(args)), template)
    except BodyError as exc:
        sys.stderr.write("check_pr_body: {}\n".format(exc))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
