# Contributing

Thank you for wanting to help the farm grow! You don't need to be a programmer.

**Tell us about a problem or an idea** in [Issues](../../issues). Look first for one like yours. For a problem, say what you did, what you expected and what happened. Remove your public address and your friends' names from any log.

**Improve a translation:** edit your language's file in `locales`. Keep the words in braces, such as `{name}`, as they are. Short and friendly beats literal.

**Change the code:**

1. For something big, open an issue first, so nobody works in vain.
2. Fork the repository, and create a branch.
3. Read [how the program is built](docs/ARCHITECTURE.md). The [README](README.md#build-it-yourself) explains how to run it.
4. Before sending, run `npm run check`, `cargo clippy --workspace --all-targets` and `cargo test --workspace`. A fix should come with a test that fails without it.
5. Open a pull request that says what changes for the person who uses the app.

**Drawings and sounds** must be your own, or free to use and share. No files or characters from Minecraft or other games, please.

By contributing you agree that your work is shared under the [MIT license](LICENSE), and to follow our [code of conduct](CODE_OF_CONDUCT.md).
