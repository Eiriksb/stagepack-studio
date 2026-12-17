# Ready-made components: what was checked

The starter set has five more: `BigNumber`, `Quote`, `Timeline`, `Compare` and `Progress`. The Insert tab's list of components says under each name what it is. One put on a slide has words in it to write over and a size that suits it, where it was blank before.

Both come from the comment above the component: its first sentence, and the tag after a line `For example:`. So a component of your own can have them too. How is in [`components.md`](../guide/components.md).

## Checked by tests

- `examples` (with the compiler): each of the nine builds, and draws what it is given.
- `library`: what is read from a comment, and that each of the nine has a one-sentence description, an example and a size.
- `library`: a starter still as an earlier version had it is brought up to date when the library is opened, and one that was edited, imported or removed is left alone. Another test fails when a starter changes, and says where to note what it was.
- `ui_palette`: the description in the list, a component starting as its example, and values its arguments can't hold left out.

The nine were also drawn with their own examples, by `check` and `picture`, and looked at.

## For the owner to check by hand

- [ ] The list's look, with a description under each name.
- [ ] After starting the app, the library's own `Kicker` has example words when put on a slide.
- [ ] Put a few on a slide, and write over their words.

## Left over

- In a component, `.size(…)` straight on `children.lead(i)` or `children.sub_items(i)` is ignored unless another style, such as `.weight(…)`, comes first. `Compare` is written that way round.

## The last run

Clippy ok; the app's unit tests, every test file that uses the list or the library, and the components step with the compiler ok. The full quick suite hadn't been run on this change when it was committed.
