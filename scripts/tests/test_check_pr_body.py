"""Unit tests for scripts/check_pr_body.py.

The checker is the whole enforcement mechanism, so these tests carry the same
weight the worktree guard tests do: a body check whose matching logic is only
ever exercised against the happy path is a check that reports green on the PRs
it was written to catch.

Every case here is pure text in, exit status out - no network, no git, no
repository state - so the suite stays fast and can run anywhere.
"""
from __future__ import annotations

import importlib.util
import sys
from pathlib import Path

import pytest

SCRIPTS = Path(__file__).resolve().parents[1]
REPO = SCRIPTS.parent

if str(SCRIPTS) not in sys.path:
    sys.path.insert(0, str(SCRIPTS))


def load_module():
    spec = importlib.util.spec_from_file_location(
        "check_pr_body", SCRIPTS / "check_pr_body.py"
    )
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


check_pr_body = load_module()

TEMPLATE_PATH = REPO / ".github" / "pull_request_template.md"


@pytest.fixture(scope="module")
def template() -> str:
    return check_pr_body.read_template(TEMPLATE_PATH)


def run(argv, capsys):
    """main() plus the captured stderr, so a test can assert both halves."""
    code = check_pr_body.main(argv)
    captured = capsys.readouterr()
    return code, captured.err, captured.out


def filled_body(**overrides) -> str:
    """The template with the placeholders answered, which is what a good PR is."""
    body = (
        "## Why\n\n"
        "Agents kept opening pull requests with a one-line body, so a reviewer had\n"
        "no statement of the problem and no evidence the change was checked.\n\n"
        "## What changed\n\n"
        "- Added a CI check that reads the pull request body.\n"
        "- Left the deployment pipelines untouched.\n\n"
        "## Validation and proof\n\n"
        "- [x] Focused tests pass\n"
        "- [ ] Existing control behavior is covered\n"
        "- [ ] UI proof is attached when relevant\n"
        "- [x] A fresh reviewer or agent reviewed the diff\n"
    )
    for name, value in overrides.items():
        body = body.replace(overrides.get("_placeholder", "\0"), value)
    return body


# ------------------------------------------------------------- the happy path ---


def test_the_template_itself_passes(template, capsys):
    """A body that is the template verbatim is the floor, not the ceiling."""
    code, err, _ = run(["--body-text", template], capsys)
    assert code == 0, err


def test_a_filled_in_body_passes(capsys):
    code, err, _ = run(["--body-text", filled_body()], capsys)
    assert code == 0, err


def test_a_body_that_keeps_the_html_comment_passes(template, capsys):
    code, err, _ = run(["--body-text", "<!-- a note -->\n" + template], capsys)
    assert code == 0, err


def test_repo_specific_items_after_the_proof_section_pass(capsys):
    """The template tells repos to add items rather than reword the sections."""
    body = filled_body() + (
        "\n- [ ] Version bumped 1.2.3 -> 1.3.0\n"
        "\n## Repo-specific\n\n"
        "- [ ] The admin portal screenshot is attached\n"
    )
    code, err, _ = run(["--body-text", body], capsys)
    assert code == 0, err


def test_nested_headings_do_not_break_the_check(capsys):
    body = filled_body().replace("## What changed", "## What changed\n\n### Detail")
    code, err, _ = run(["--body-text", body], capsys)
    assert code == 0, err


def test_an_appended_checkbox_label_passes(capsys):
    """A repo may qualify an item; the item still counts as present."""
    body = filled_body().replace(
        "- [x] Focused tests pass",
        "- [x] Focused tests pass (pytest tests/ -q, 251 passed)",
    )
    code, err, _ = run(["--body-text", body], capsys)
    assert code == 0, err


def test_crlf_and_trailing_whitespace_pass(template, capsys):
    """A body pasted through a tool that rewrites line endings still counts."""
    body = template.replace("\n", "\r\n") + "   \n"
    code, err, _ = run(["--body-text", body], capsys)
    assert code == 0, err


def test_a_utf8_bom_passes(template, capsys):
    code, err, _ = run(["--body-text", "\ufeff" + template], capsys)
    assert code == 0, err


# ------------------------------------------------------- each way it must fail ---


@pytest.mark.parametrize("heading", ["Why", "What changed", "Validation and proof"])
def test_each_missing_heading_fails_and_is_named(heading, template, capsys):
    body = "\n".join(
        line for line in template.split("\n") if line.strip() != "## " + heading
    )
    code, err, _ = run(["--body-text", body], capsys)
    assert code == 1
    assert "## " + heading in err


def test_an_empty_body_fails_on_the_first_heading(template, capsys):
    code, err, _ = run(["--body-text", ""], capsys)
    assert code == 1
    assert "## Why" in err


def test_a_one_line_body_fails(template, capsys):
    """The agent-eating-the-template case this exists for."""
    code, err, _ = run(["--body-text", "Summary of changes and test results."], capsys)
    assert code == 1
    assert "## Why" in err


def test_a_reworded_heading_fails(capsys):
    body = filled_body().replace("## What changed", "## Changes")
    code, err, _ = run(["--body-text", body], capsys)
    assert code == 1
    assert "## What changed" in err


def test_a_similar_but_different_heading_fails(capsys):
    """'## Why not' is not '## Why'; the match is the title, not a prefix."""
    body = filled_body().replace("## Why\n", "## Why not\n")
    code, err, _ = run(["--body-text", body], capsys)
    assert code == 1
    assert "## Why" in err


def test_headings_below_the_toplevel_are_accepted_as_headings(capsys):
    """'(1)' in a numbered list is prose, not a heading, even if it starts with ##."""
    body = filled_body().replace("## Why", "###### Why", 1)
    code, err, _ = run(["--body-text", body], capsys)
    assert code == 0, err


@pytest.mark.parametrize(
    "item",
    [
        "Focused tests pass",
        "Existing control behavior is covered",
        "UI proof is attached when relevant",
        "A fresh reviewer or agent reviewed the diff",
    ],
)
def test_each_missing_checkbox_item_fails_and_is_named(item, capsys):
    body = "\n".join(
        line
        for line in filled_body().split("\n")
        if item not in line
    )
    code, err, _ = run(["--body-text", body], capsys)
    assert code == 1
    assert item in err


def test_headings_without_the_checklist_fail(capsys):
    """The three sections are not enough; the proof list is the evidence."""
    body = (
        "## Why\n\nBecause.\n\n"
        "## What changed\n\n- Everything.\n\n"
        "## Validation and proof\n\nIt works, honestly.\n"
    )
    code, err, _ = run(["--body-text", body], capsys)
    assert code == 1
    assert "Focused tests pass" in err


def test_an_unchecked_box_still_counts(capsys):
    """An unticked box with a reason is honest; the check is the item, not the tick."""
    body = filled_body().replace("- [x]", "- [ ]")
    code, err, _ = run(["--body-text", body], capsys)
    assert code == 0, err


def test_an_uppercase_x_counts(capsys):
    body = filled_body().replace("- [x]", "- [X]")
    code, err, _ = run(["--body-text", body], capsys)
    assert code == 0, err


def test_a_starred_checkbox_counts(capsys):
    """Markdown allows '*' as the bullet; GitHub renders both."""
    body = filled_body().replace("- [x]", "* [X]")
    code, err, _ = run(["--body-text", body], capsys)
    assert code == 0, err


# ------------------------------------------------------ how the body arrives ---


def test_a_body_file_is_read(tmp_path, capsys):
    path = tmp_path / "pr-body.md"
    path.write_text(filled_body(), encoding="utf-8")
    code, err, _ = run(["--body", str(path)], capsys)
    assert code == 0, err


def test_a_body_file_that_is_missing_fails(tmp_path, capsys):
    code, err, _ = run(["--body", str(tmp_path / "nope.md")], capsys)
    assert code == 1
    assert "cannot read the pull request body" in err


def test_the_body_can_arrive_on_stdin(monkeypatch, capsys):
    import io

    monkeypatch.setattr(sys, "stdin", io.StringIO(filled_body()))
    code, err, _ = run(["--body-stdin"], capsys)
    assert code == 0, err


def test_stdin_is_the_default_when_nothing_is_named(monkeypatch, capsys):
    import io

    monkeypatch.setattr(sys, "stdin", io.StringIO(filled_body()))
    code, err, _ = run([], capsys)
    assert code == 0, err


# ------------------------------------------------------------- the template ---


def test_the_script_finds_its_own_repository_template(capsys, monkeypatch):
    """With no arguments at all, it uses the template beside it."""
    code, err, _ = run(["--body-text", TEMPLATE_PATH.read_text(encoding="utf-8")], capsys)
    assert code == 0, err


def test_a_missing_template_fails_closed(tmp_path, capsys):
    """A repo with no template must never report green."""
    code, err, _ = run(
        ["--body-text", filled_body(), "--template", str(tmp_path / "absent.md")],
        capsys,
    )
    assert code == 1
    assert "cannot read the pull request template" in err


def test_repo_root_resolves_the_default_template_path(tmp_path, capsys):
    code, err, _ = run(
        ["--body-text", filled_body(), "--repo-root", str(tmp_path)],
        capsys,
    )
    assert code == 1
    assert str(tmp_path / ".github" / "pull_request_template.md") in err


def test_an_explicit_template_overrides_repo_root(tmp_path, capsys):
    override = tmp_path / "template.md"
    override.write_text("# anything\n", encoding="utf-8")
    code, err, _ = run(
        [
            "--body-text", filled_body(),
            "--repo-root", str(tmp_path / "elsewhere"),
            "--template", str(override),
        ],
        capsys,
    )
    assert code == 0, err


def test_the_failure_message_prints_the_template(template, capsys):
    """The message is the fix, so it has to carry the whole thing."""
    code, err, _ = run(["--body-text", "fix: stuff"], capsys)
    assert code == 1
    for heading in ("## Why", "## What changed", "## Validation and proof"):
        assert heading in err
    assert "- [ ] Focused tests pass" in err


def test_a_valid_body_writes_nothing_to_stderr(capsys):
    code, err, out = run(["--body-text", filled_body()], capsys)
    assert code == 0
    assert err == ""
    assert out == ""
