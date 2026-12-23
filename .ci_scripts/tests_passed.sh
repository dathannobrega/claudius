#!/usr/bin/env bash
# Whether a run of the workflow "Claudius Online" lets its commit become a release: everything passed, except that GitHub may have had
# no computer for one of the two kinds of Mac. `same-everywhere` checks that the other one was there.
#
#   tests_passed.sh RUN        GITHUB_REPOSITORY
set -euo pipefail
jobs=$(gh api --paginate "repos/$GITHUB_REPOSITORY/actions/runs/$1/jobs?per_page=100" --jq '.jobs[] | "\(.conclusion) \(.name)"')
echo "$jobs"
grep -qx "success same-everywhere" <<< "$jobs"
! grep -vE '^success |^cancelled hashes \(macos-' <<< "$jobs"
