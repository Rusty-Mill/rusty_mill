# Third-party notices: rl_replay

`rl_replay` is first-party code with no external dependencies. Where it follows
a published implementation closely, that work is credited here.

## boxcars 0.11.5

- Source: <https://crates.io/crates/boxcars> (author: Nick Babcock), MIT license.
- Followed in: the property-to-attribute table, the archetype-to-class table
  and the spawn-trajectory table (`src/data.rs`); the bit encodings of
  vectors, quaternions, rotations and the compressed int (`src/bits.rs`,
  `src/model.rs`); the attribute payload layouts and their version gates
  (`src/attribute.rs`); and the net-cache resolution order (`src/network.rs`).
- Also used, as a dev-dependency test oracle only (never shipped):
  `tests/boxcars_oracle.rs` and `tests/network_oracle.rs` compare every
  committed sample, header and frame, against it.

boxcars is licensed under the MIT license; its copyright notice and permission
notice apply to the portions above:

> Permission is hereby granted, free of charge, to any person obtaining a copy
> of this software and associated documentation files (the "Software"), to deal
> in the Software without restriction, including without limitation the rights
> to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
> copies of the Software, and to permit persons to whom the Software is
> furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all
> copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
> IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
> FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
> AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
> LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
> OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
> SOFTWARE.
