# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q250: how many entries does one agent get in the practice run?

**Waits for it:** the start of the practice run, from about 11:50 on 30 December.

The table of groups is decided, and the highest number of entries in one group is a setting that Claude proposes after measuring. Your numbers for the practice run did not name it. The 54 required entries of `toymin` give these groups: loads and stores 30, arithmetic 10, frames and copies 8, constants and addresses 3, comparisons and branches 3. Source: `vb work-list` for `toymin` without rules, and the table in [decisions](decisions.md#details-of-the-selection-harness).

**Options:** (a) at most 10. Loads and stores then go to three agents, and there are seven agents in the first round, four at once. (b) At most 30. No group is split, and one agent has most of the budget. (c) At most 5, so twelve agents. More of them need the same rules, such as a constant in a register.

**Recommendation:** a, only for this run. Its log then shows whether 10 is a good number. The time limit for a proof is the normal 60 seconds.

### Q251: can a value between two instructions be in a register that never changes?

**Waits for it:** `constant-registers`, which is part of the joint version, from about 12:15 on 30 December.

Q210 says that the prover tries registers such as RISC-V's `x0` "for each operand that is only read". A rule has two kinds of these: operands of the pattern (`$a` in `(add $a $b)`), and values that one instruction of the rule passes to the next (`$t`). The prover tries `x0` only for the first kind. The random tester also does it for the second kind in one special case, so it called a rule wrong that the prover had proved. That would stop a run. No wrong rule is proved by this, and no instruction of today's ISAs is affected. Source: the reviewer tried it with a changed `add`.

**Options:** (a) Only operands of the pattern, and the random tester is corrected. The author and the reviewer both read LLVM's source and found no way in which the compiler puts a value between two instructions into such a register. (b) Both kinds, and the prover is corrected. This is stricter, and would refuse a few right rules on an ISA with such odd instructions.

**Recommendation:** a, because the prover should describe what the compiler does. docs/trust.md names what this depends on in LLVM.

### Q252: three details of `run`

**Waits for it:** the end of B12, from about 13:00 on 30 December. The rest of it is being built.

`run` shows an agent what a few instructions do with given values. What is decided about it (Q208) shows only values such as `$a`.

1. **How does an agent give the other values?** (a) Everything with a name goes into `values`, written as in a rule: `$a`, `#c`, `@s`, and registers and flags by their ABI name, such as `sp`. The address of the first instruction is asked for only if an instruction depends on it. Memory is a second, optional argument with bytes in the order of their addresses, such as `"0x100": "78 56 34 12"`. (b) The same, but memory as 32-bit words in the byte order of the ISA. That is shorter, but awkward for bytes and halfwords.
2. **Can an agent choose the registers?** (a) Not now. Different names are in different registers. The answer cannot show what happens if the compiler puts two names in one register, and the tool's description says so. A proof covers that case, because it is about all registers. (b) An optional argument for it, with more text for every agent.
3. **What does `run` refuse,** besides more than 50 instructions? (a) What can't be run: wrong operands, one register that needs two values, two operands that must differ, and a jump before the end. It runs what a rule may not do, such as writing `sp`, and shows it. (b) Everything that a rule may not do.

**Recommendation:** a for all three. Nothing is accepted because of an answer of `run`, so 3 (a) lets nothing wrong through.

### Q253: very many far jumps to one place

**Waits for it:** one of the random mixes, and so the joint version, from about 12:45 on 30 December.

If a jump does not reach its target and no register is free, LLVM saves a register before the jump and restores it in an extra block directly before the target. Each jump gets a block of its own. With enough of them, a jump cannot reach over these blocks, needs a register again, and gets one more block. **The compiler then never ends, and uses all memory.** It gives no wrong program. Main has the same code, but no test there shows it.

On toyshort, whose jumps reach 2 KiB, a function of 20 KB with 300 to 400 `goto` to one label is enough (measured). All other ISAs would need far more, by calculation: RISC-V about 130,000 far jumps to one place, in a function of at least 3 MB, and ARM and OpenRISC millions. LLVM's own backend for RISC-V has the same limit by reading. We found no issue about it at LLVM.

**Options,** all without a change to LLVM. None changes a function without far jumps.
- (a) All far jumps to one target share one restore block. This removes the cause, and makes the code smaller. It is not tried yet.
- (b) Large functions keep a register free, as LLVM's AMDGPU backend does. That costs speed, and the loop stays possible.
- (c) The compiler counts these blocks, and stops with a clear error. Correct programs are refused, but it is small.

**Recommendation:** (c) now, so that the joint version does not wait, and (a) afterwards as a small change of its own. (c) then stays as a safety net. The random mixes count a program with this error as skipped, as they do for "ran out of registers".

### Q254: does `cargo test` fail for a contradiction in a stored proof?

**Waits for it:** nothing. It is one more line in a test.

If the solver gave two opposite answers about a rule, the file with its stored proof says `contradicted`. You decided that `vb prove` then fails and `vb generate` still accepts the rule (Q246). Nothing is decided about `cargo test`. At the moment it passes with such a file in git.

**Options:** (a) `cargo test` fails, and names the rule. (b) It passes, and only `vb prove` and the script that proves all rules fail.

**Recommendation:** a. A contradiction means that something is wrong with the prover or the solver, and `cargo test` is what everybody runs.

### Q255: four details of the limits for agents

**Waits for it:** the end of [the first attacks](https://github.com/jso8910/verified-backend/pull/63), from about 13:00 on 30 December.

1. **One attempt that is too long for the list.** You decided that `work_list` shows only the newest attempts at an entry that fit into 100,000 characters (Q241). A submission has at most 64 KiB, but in the answer, each quotation mark becomes two characters. So one submission with 60,000 of them is longer than the limit, and the list then shows no attempts at all, only how many it left out (the reviewer tried it). (a) Such an attempt is shortened, with a note that says so, and the older ones that fit are still shown. (b) It is skipped, and the older ones that fit are shown. (c) As it is now.
2. **Spaces that are not the normal one,** such as U+00A0, the space without a line break. You decided that rule files refuse control characters and invisible characters (Q243). These spaces look like a normal one, and the change refuses them too. (a) They stay refused. (b) They are allowed in comments.

3. **The name of the tool that an agent calls.** You decided that all arguments of a call together have at most 128 KiB (Q242), and did not mention the name. An unknown name of up to 4 MiB therefore goes into the log. (a) The name counts for the 128 KiB too. (b) It gets a limit of its own, such as 100 characters.

4. **Many outdated rules in one call.** If a replacement names a rule that changed in the meantime, the tool refuses it and shows the new version, as you decided. With 40 different long rules, a call of 1,107 bytes gets an answer of 804,721 bytes (the reviewer tried it). (a) The new versions are shown up to 100,000 characters together, like the attempts in `work_list`, and the other rules are only named. (b) At most a few, such as 5, are shown.

**Recommendation:** 1 b, because it is simple, and nobody writes such an attempt except as an attack. 2 a, because nobody can tell them from a normal space. 3 a, because it needs no second limit. 4 a, because the limit exists already.

### Q256: when does the random tester stop for a narrow condition?

**Waits for it:** nothing. It only saves time in the search, because each right rule with such a condition costs a second.

For a rule with a condition such as `c == 16`, the tester first tries inputs near the numbers of the rule, and is finished with them after about 1,000 passed inputs. Then it tries normal ones, of which only few have `c == 16`. It stops early only if 5,000 were skipped and none passed ([rules](rules.md)). Here, a few pass by chance, so it uses the whole second. Source: measured by the author on OpenRISC. You decided that nearly all inputs count as skipped if there are more than 1,000 for each one that passed.

**Options,** only for the case that the inputs near the numbers are finished: (a) As it is. (b) The normal inputs stop after 5,000 skipped ones if fewer than 5 passed, which is the same ratio of 1,000 to 1. The rule then gets the notice that it was tested only near its numbers. (c) A shorter time limit, only in the search.

**Recommendation:** b. The 1,000 passed inputs near the numbers stay, and the proof decides anyway.

### Q257: may a rule calculate a number inside the name of an operand?

**Waits for it:** nothing now. It is needed before a run uses the larger patterns of the search on ARM.

On ARM, `add` can shift its second operand first: `add r0, r1, r2, lsl #5`. In our specification, the kind of the shift and its distance are one operand, whose names are texts such as `lsl #5`. A rule can calculate such a name only if all of it is a number ([rules](rules.md)). So `(add $a (shl $b #c))` cannot be one rule, and the search writes one for each distance. About 1,980 of the 2,063 larger patterns that it found on ARM are of this kind, and 2,062 of them were proved (measured by the author with unfinished code). ARM has 98 hand-written rules.

**Options:** (a) Keep it: 31 rules for each operation and kind of shift. No trusted code changes, but the rule file gets large, and nobody has measured what that does to the size and speed of the compiler. An LLM that wants such a rule has to write 31. (b) A name can have a calculated number in it, such as `shift="lsl #{c}"`. That needs about 64 rules instead of 1,980, but changes the notation, the rule check, the prover and the generated C++. (c) The specification splits this operand into kind and distance.

**Recommendation:** a for the search now, and b as a unit of its own before the first run that uses these rules. It changes the prover, so it gets a strict review.

The next one is Q258.
