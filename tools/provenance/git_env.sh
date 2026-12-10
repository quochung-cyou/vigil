# git in a self-test's own scratch repository (#205), for shell; tools/provenance/git_env.py is the
# Python one, with the same variables (tools/provenance/test_git_env.py holds the two lists equal
# and plants the variables for both). Sourced:
#
#   . "$ROOT/tools/provenance/git_env.sh" && vigil_git_own_repo
#
# unsets, in the calling shell, every variable that sends git to another repository, work tree or
# index than the one its -C or working directory finds, so neither the self-test's own git nor the
# script's functions it drives on its scratch repository inherit one. (On 2026-11-19 a run with a
# forced GIT_DIR made a test's `git init` write core.worktree into the shared repository's config.)
# A command that names its own index (GIT_INDEX_FILE=... git ...) still gets it.

VIGIL_GIT_REDIRECTS=(GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_COMMON_DIR GIT_OBJECT_DIRECTORY)

vigil_git_own_repo() {
  unset "${VIGIL_GIT_REDIRECTS[@]}"
}
