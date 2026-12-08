# Contributing to Craft Port

These guidelines apply to contributions to Craft Port, including code, bug reports, localization, and review discussions.

Craft Port is maintained in spare time. Please respect the maintainers' time by keeping changes small, focused, and well-thought-out.

## Core Principles

- Before starting on a feature or fix, check open issues, pull requests, and active branches to ensure no one is already working on it.
- Do not bundle multiple unrelated features, refactors, or sweeping architectural changes into a single pull request. Large multi-module PRs are difficult to review and will be closed.
- Before implementing new subsystems, UI workflows, or changes to on-disk storage layouts, open an issue to align on the design first.
- Avoid introducing unnecessary crate dependencies or extra metadata/index files inside user instance directories when stateless or lightweight alternatives exist.

## Responsibility and AI Assistance

You are responsible for everything you submit, regardless of the tools you use.

- If you use AI coding agents, ensure they strictly follow the repository's [`AGENTS.md`](AGENTS.md) rules, and do not modify or bypass `AGENTS.md` in your pull request.
- Do not credit AI tools in commit messages through `Co-authored-by`, `Assisted-by`, or similar attribution.
- Do not submit code you have not read, tested, and understood. Be prepared to explain your design choices and answer review questions in your own words.
- Raw, unedited dumps from AI coding agents that touch dozens of files or rewrite unrelated code will be rejected without detailed review.
- Ensure your changes build cleanly and pass all local checks described in [Development and Code Quality](README.md#3-development-and-code-quality).

## Maintainer Discretion

The maintainers may decline or close any issue or pull request at their discretion—especially if it conflicts with the project's architecture, ignores these guidelines, or requires disproportionate effort to review and maintain.
