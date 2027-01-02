#!/usr/bin/env bash
set -euo pipefail

if [[ "$GITHUB_EVENT_NAME" == push && "$GITHUB_REF_TYPE" == tag ]]; then
  crate="${GITHUB_REF_NAME%%-v*}"
  version="${GITHUB_REF_NAME#*-v}"
  case "$crate" in
    midrank|mathglyph|outlinemd|scrollmap|treeloom) ;;
    *)
      echo "Unexpected crate tag '$GITHUB_REF_NAME'" >&2
      exit 1
      ;;
  esac
  if [[ "${crate}-v${version}" != "$GITHUB_REF_NAME" ]]; then
    echo "Malformed crate tag '$GITHUB_REF_NAME' (expected <crate>-v<version>)" >&2
    exit 1
  fi
  manifest_version=$(cargo xtask crate version "$crate")
  if [[ "$version" != "$manifest_version" ]]; then
    echo "Tag '$GITHUB_REF_NAME' version ($version) does not match crates/$crate/Cargo.toml ($manifest_version)" >&2
    exit 1
  fi
  cargo xtask crate notes "$crate" "$version" > /dev/null
  {
    echo "crates=$crate"
    echo "crate=$crate"
    echo "version=$version"
  } >> "$GITHUB_OUTPUT"
elif [[ "$INPUT_CRATE" == all ]]; then
  if [[ "$INPUT_PUBLISH" == true ]]; then
    echo "Publishing via workflow_dispatch requires selecting a single crate, not 'all'" >&2
    exit 1
  fi
  {
    echo "crates=midrank mathglyph outlinemd scrollmap treeloom"
    echo "crate="
    echo "version="
  } >> "$GITHUB_OUTPUT"
else
  if [[ "$INPUT_PUBLISH" == true && "$GITHUB_REF" != "refs/heads/main" ]]; then
    echo "Publishing via workflow_dispatch is restricted to refs/heads/main (got '$GITHUB_REF')" >&2
    exit 1
  fi
  manifest_version=$(cargo xtask crate version "$INPUT_CRATE")
  if [[ "$INPUT_PUBLISH" == true ]]; then
    cargo xtask crate notes "$INPUT_CRATE" "$manifest_version" > /dev/null
  fi
  {
    echo "crates=$INPUT_CRATE"
    echo "crate=$INPUT_CRATE"
    echo "version=$manifest_version"
  } >> "$GITHUB_OUTPUT"
fi
