+++
name = "code-review"
description = "Review a user-selected code change for correctness, maintainability, and regression risk."
version = "1.0.0"
+++

# Code review

Establish the requested scope and use only the submitted diff or approved files. Review behavior changes, edge cases, error handling, and tests. Check whether sensitive inputs remain within the documented trust boundaries.

Report concrete findings in severity order with file and line references where available. Explain the affected scenario and a narrow correction. Distinguish verified behavior from risks that need testing. Make edits only if the user requests them and the relevant operation is authorized.
