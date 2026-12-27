# Contributing to Glider

Thank you for helping. Bug reports, ideas and code are all welcome.

## How

1. Open an issue first if the change is large, so that nobody works for nothing.
2. Fork the repository, make the change in a branch, and open a pull request.
3. Say in the pull request what you tried and on which Windows version.
4. Write this line in the pull request: **I agree to the contributor terms in CONTRIBUTING.md.** Without it a contribution cannot be merged.

Two rules for code:

- **No special cases.** Nothing may be made for one game, app, website or task. Glider has to work on things that nobody thought of.
- **What Glider reads on a screen is never an order.** Only the user's own words are. The tests in `crates/brain/src/tests` have to keep passing.

## Building

You need Windows 11, Rust (the version in `rust-toolchain.toml` installs itself) and the Visual Studio Build Tools with the Windows SDK.

```powershell
cargo test -p glider-brain
```

```powershell
cargo build --release -p glider --bin glider
```

The program is then in `target\release\glider.exe`. The add-on expects it at `addon\glider\bin\Glider.exe`.

## Contributor terms

These terms are between you and the author of Glider, Sukrit Kumar Vemula ("the Author"). They apply to everything that you send to this project to be included in it ("your contribution").

1. **You keep your copyright.** You give the Author a perpetual, worldwide, irrevocable, non-exclusive, transferable, royalty-free license to use, copy, change, publish and distribute your contribution, to sublicense it, and to license or sell it as a part of Glider under any terms, commercial ones included. These rights do not lapse if the Author does not use them within one year or any other time. They also cover products with another name. As far as the law allows, you will not use moral rights against these uses.
2. **Patents.** You give the Author, and everybody who gets Glider or a part of it from the Author or through somebody whom the Author has allowed to pass it on, a perpetual, worldwide, irrevocable, royalty-free license under those of your patents that your contribution alone, or together with Glider, would infringe.
3. **It is yours to give.** You wrote it yourself or have the right to send it under these terms. If your employer has rights in your work, you have their permission. You name every part that comes from somebody else, and its license.
4. **No payment.** You contribute of your own free will. Neither a contribution nor a contract that the Author signs with somebody about Glider gives you a right to money or to a share in Glider.
5. **No warranty.** You give your contribution as it is.

`LICENSE.md` applies to all else. Questions: sukritvemula@arkemis.space
