# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q564.

**Q562, what remains: does "Lanai's flags after a false condition are unknown" (Q409) also mean `select`?** The effect is built now, and only its use for `select` depends on this. `select` has a condition too and can set flags. But it always writes its result, and the flags come from this result. So the writer and the coordinator read [Q409](decisions.md#an-unknown-value-and-a-load-that-is-thrown-away) as not being about `select`.

- a) `select` is not meant, and its flags stay as they are.
- b) `select` is meant too, and its flags become unknown.

Recommendation: a.

**Q563: which form does the effect "this register or flag gets an unknown value" have in `isa-spec`?** [Q562](decisions.md#an-unknown-value-and-a-load-that-is-thrown-away) decided that it is built now, but not its form. The writer waits for the answer since 31 December 2026, 21:25, and with it Lanai's flags (Q409). No run waits. All three forms can say what was decided for Lanai, for the carry flag after ARM's `muls` and for Lanai's `popc`. In all three, each execution gets a new unknown value.

- a) The existing effect "write a register" gets one more field: whether the value is known. If it is not, the register gets any value. An overwritten flag counts as overwritten without new logic. Risk: code that ignores the new field would take the value as known, and the compiler does not warn. So the writer goes through all of about 40 places by hand, and the strict review does it again.
- b) A second effect, "forget this register". The compiler then reports most places that do not handle it. But Lanai needs two effects for one flag, with opposite conditions, and two analyses must learn that they belong together. Otherwise the old flag counts as still needed.
- c) An unknown value as an expression, so that also single bits of a register can be unknown. This goes further than what was decided, and needs a new check that refuses unknown addresses and conditions. The writer knows of no instruction that needs it, but has not searched the manuals.

Two details belong to a): the description of such an instruction, which rule-writing agents see too, says `if COND: z = VALUE, otherwise z is unknown`. And when two forms of an instruction are compared, an unknown value is equal to nothing, which is the strict choice.

Source: the writer's reading of the code. Nothing of it is built or measured.

Recommendation of the writer and the coordinator: a, with both details.
