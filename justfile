default: test

hooks:
    prek install

preview:
    cargo run --locked --example preview

test:
    cargo test --locked

build:
    cargo build --locked --release

check:
    cargo fmt --check
    cargo clippy --locked -- -D warnings
    cargo test --locked

# Bump the Cargo version and commit it locally.
[positional-arguments]
bump part="patch":
    #!/usr/bin/env sh
    set -eu
    if [ "$(git branch --show-current)" != main ]; then
        printf 'Bump from main only\n' >&2
        exit 1
    fi
    if [ -n "$(git status --porcelain -- Cargo.toml Cargo.lock)" ]; then
        printf 'Commit or set aside changes to Cargo.toml and Cargo.lock before bumping\n' >&2
        exit 1
    fi
    case "$1" in
        patch|minor|major) ;;
        *) printf 'Expected patch, minor, or major\n' >&2; exit 1 ;;
    esac
    cargo set-version --bump "$1"
    version=$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["packages"][0]["version"])')
    git commit --only -m "version: bump to v$version" -- Cargo.toml Cargo.lock

# Publish main and its version tag together.
release:
    #!/usr/bin/env sh
    set -eu
    if [ "$(git branch --show-current)" != main ]; then
        printf 'Release from main only\n' >&2
        exit 1
    fi
    if [ -n "$(git status --porcelain)" ]; then
        printf 'Commit all release changes before publishing\n' >&2
        exit 1
    fi
    version=$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["packages"][0]["version"])')
    tag="refs/tags/v$version"
    if git show-ref --verify --quiet "$tag"; then
        if [ "$(git rev-parse "$tag^{commit}")" != "$(git rev-parse HEAD)" ]; then
            printf 'Tag v%s does not point to HEAD; resolve it explicitly before releasing\n' "$version" >&2
            exit 1
        fi
    else
        git tag -a "v$version" -m "v$version"
    fi
    git push --atomic origin HEAD:refs/heads/main "$tag"
