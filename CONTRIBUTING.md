# Contributing to Neiro

Thank you for your interest in contributing to **Neiro**! Whether you're fixing a bug, improving the UI, optimizing the audio pipeline, or adding new features, pull requests and issues are always welcome.

## Prerequisites

- **Node.js** (v20+) & **pnpm**
- **Rust** (stable toolchain via `rustup`)
- **yt-dlp** on your `PATH` (used for YouTube Music stream resolution)
- On Windows: **WebView2** (included in Windows 11 / modern Windows 10)

## Local Development

```bash
# Install frontend dependencies
pnpm install

# Run in development mode (Vite + Tauri)
pnpm tauri dev
```

## Verification Before Opening a PR

Please make sure all checks pass:

```bash
# TypeScript & Svelte check
pnpm check

# Rust unit tests
cargo test --manifest-path src-tauri/Cargo.toml
```

## Pull Request Guidelines

1. Fork the repository and create a descriptive branch (`feat/...` or `fix/...`).
2. Keep changes focused and follow the existing code style.
3. Add or update unit tests for Rust/TypeScript changes where appropriate.
4. Open a pull request with a clear summary of what changed and why.

## License

By contributing, you agree that your contributions will be licensed under the [MIT License](LICENSE).
