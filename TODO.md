# TODO

## Authentication and reliability

- [ ] Test successful authentication with the Iced agent.
- [ ] Test wrong password and retry, window closure, repeated prompts, multiple identities, and Polkit restart.
- [ ] Test cancellation while authenticating and stale events from earlier requests.
- [x] Add focused tests for authentication state transitions.
- [x] Add focused tests for registration retries.
- [ ] Review password handling, including copies retained by Iced and cleanup on every exit path.
- [ ] Investigate the GPU renderer crash; the live test worked only with the software renderer.

## GTK and Soteria leftovers

- [x] Remove `gtk4` and `relm4` from `Cargo.toml` and update `Cargo.lock`.
- [ ] Verify Iced's build and runtime requirements in `package.nix` after removing GTK dependencies and `wrapGAppsHook4`.
- [x] Remove GTK dependencies from the development shell and `.github/workflows/lint.yml`.
- [x] Update the GTK descriptions in `Cargo.toml`, `flake.nix`, and `package.nix`.
- [ ] Verify translations and locale selection work without GTK.
- [x] Preserve upstream license and attribution.

## UI and configuration

- [ ] Make `just preview` use the same UI as the live agent; currently it is a separate mock.
- [ ] Verify keyboard focus, Enter, Escape, text wrapping, and accessibility.
- [ ] Add configurable styling and theme reload without restarting the agent.
- [ ] Check fixed-size dialog behavior and packaged runtime libraries on both machines.

## Release readiness

- [ ] Run formatting, Clippy, tests, and a packaged build; the user will run the Nix build.
- [ ] Update Niri startup and Nix configuration to use Polkitz only after it is verified.
- [ ] Review the fork's metadata, versioning, and eventual documentation.

The Iced agent has registered with Polkit, displayed a real request using software rendering, and handled cancellation.
