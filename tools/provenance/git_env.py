"""git in a test's own temporary repository (#205), for Python; tools/provenance/git_env.sh is the
shell one, with the same variables (test_git_env.py holds the two lists equal and plants the
variables for both).

    sys.path.append(str(<tools>/provenance)); import git_env
    git_env.own_repo(self)    # in setUp, or first in the test

For the rest of the test, the process environment has none of the variables that send git to
another repository, work tree or index than the one its -C or working directory finds: neither the
test's own git nor a tool the test runs on its repository (both inherit that environment) can write
elsewhere. (On 2026-11-19 a run with a forced GIT_DIR made a test's `git init` write core.worktree
into the shared repository's config.) The test's cleanup puts the environment back."""

from __future__ import annotations

import os
import unittest
from unittest import mock

REDIRECTS = ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY")


def own_repo(case: unittest.TestCase) -> None:
    """Remove every REDIRECTS variable from os.environ until `case` ends (its cleanup restores them)."""
    patch = mock.patch.dict(os.environ)
    patch.start()
    case.addCleanup(patch.stop)
    for name in REDIRECTS:
        os.environ.pop(name, None)
