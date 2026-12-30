# Unproved rules, for tests only

**Do not compile real programs with these rules.** People and tools wrote them by hand, to test the generator before the prover exists. Nothing has proved them. Tests on random inputs found no mistake in them, but such tests can miss mistakes.

They have the format that [Rule files](../../docs/rules.md) describes. `vb generate` refuses them without `--allow-hand-written` and `--allow-unproved`, and the code that it writes from them says that it is unproved.
