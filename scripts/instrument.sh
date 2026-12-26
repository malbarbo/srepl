#!/usr/bin/env bash
# The rustc of the crates of the workspace in scripts/coverage.sh. The
# dependencies stay as they are, since their coverage is not measured and
# Cranelift with counters is slow.
exec "$@" -C instrument-coverage
