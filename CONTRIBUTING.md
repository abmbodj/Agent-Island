# Contributing

Thanks for helping. Issues and pull requests are welcome.

## Before you build a feature

Agent Island has to stay light: 0% CPU idle, under 60 MB resident, no polling while collapsed, few dependencies. Read **Lightweight** in [`PRODUCT.md`](PRODUCT.md) and note a feature's cost and tradeoff in your PR. Visual changes follow [`DESIGN.md`](DESIGN.md).

## Setup

Xcode 26+, Rust and XcodeGen (see the README's *Build from source*).

```sh
cd core && cargo test
cd ../macos && xcodegen generate && xcodebuild -project AgentIsland.xcodeproj -scheme AgentIsland -configuration Debug build CODE_SIGNING_ALLOWED=NO
```

## Pull requests

- Branch from `main`; keep PRs small and focused.
- Tests pass and the app builds. CI runs both.
- Say what changed and why, and what you checked on the real app.
- Hook payload fixtures in `fixtures/` should be real captures with personal paths removed.

By contributing you agree your work is licensed under the [MIT License](LICENSE).
