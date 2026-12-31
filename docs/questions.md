# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## The new benchmark programs: Q376 and Q377

**Waits:** the merge of the ten new programs, from about 31 December, 3:00, and then [the draw of the hidden half](decisions.md#more-programs-for-the-benchmark). An agent measured all programs on all eight ISAs, with the right result everywhere, and calculated the pairs with a script by [the decided rules](decisions.md#test-programs).

**Q376: Which programs form the last pairs?** It is decided that groups of similar length form pairs, and that the longest integer group is left over and gets a floating-point partner (Q277). Until now this was `depthconv`. But four of the new programs are longer (lengths in millions of instructions): `depthconv` 35.1, micro-ecc 40.7, Monocypher 41.7, CMSIS-DSP 43.0 and CMSIS-NN 46.4. micro-ecc signs only once already, so it cannot become shorter. Pairs 1 to 3 of the new programs work as decided, and so do all old pairs except `depthconv` with `audiobeam`.
- **(a, recommended)** CMSIS-NN repeats its work 6 times instead of 8. Then the pairs are CMSIS-NN with `depthconv` (both neural networks), micro-ecc with Monocypher (both cryptography, as decided), and CMSIS-DSP with `audiobeam` (both process signals). This splits the decided pair of CMSIS-NN and CMSIS-DSP. So both can be hidden, or both visible.
- **(b)** CMSIS-DSP repeats its work 240 times instead of 280. Then the pairs are `depthconv` with CMSIS-DSP, micro-ecc with Monocypher, and CMSIS-NN with `audiobeam`. This splits the same pairs, and the new ones fit less well.
- **(c)** All decided pairs stay, and `depthconv` is left over although it is not the longest. This needs an exception to Q277, and a change with a review in the code that chooses the hidden half.
- **(d)** Nothing changes. Then the pairs are `depthconv` with micro-ecc, Monocypher with CMSIS-DSP, and CMSIS-NN with `audiobeam`. This splits both decided pairs.

The numbers for (a) and (b) are calculated. They are being measured now, so no answer needs another measurement.

**Q377: What is the group of the ten new programs called in the list, like "Embench" for others?** The tool withholds each report of an agent that contains such a name or the name of a program as a whole word, so that nobody learns which programs are hidden (read in the code).
- **(a, recommended)** "Applications", like the test that runs them. Then a report with the ordinary word "applications" is withheld too. Nothing secret gets out, but a harmless report can be lost.
- **(b)** A name that nobody writes by accident, such as "DeviceLibraries". The test gets the same name.

In both cases, the program `printf` has the same effect: reports that mention `printf` are withheld.

The next one is Q378.
