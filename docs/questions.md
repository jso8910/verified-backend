# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Q532: how do we get GCC for OpenRISC?

**Waits for the answer:** only the comparison of OpenRISC with GCC. No merge and no run waits.

You decided that OpenRISC is compared with GCC. It is not installed here.

- **a) (recommended) Take the ready package of this computer's distribution, without installing it.** Claude downloads `or1k-elf-gcc` 15.2.0 from the official Arch repository, checks its signature, and unpacks it into a folder beside our LLVM. The system does not change, and deleting the folder removes everything.
- **b) You install the same package yourself,** with `sudo pacman -S or1k-elf-gcc`. The system's updates then also change the compiler, so later comparisons could use another version.
- **c) Build the newest GCC, 16.2.0, from its source,** in a folder of the project. This needs a build whose time nobody has measured.

**Checked on 31 December 2026:**

- `pacman -Si or1k-elf-gcc`: version 15.2.0, 34 MB to download and 356 MB unpacked.
- `or1k-elf-binutils` 2.45.1, which it needs, is already installed (`pacman -Ss or1k`).
- The newest version on ftp.gnu.org is 16.2.0, with 102 MB of source.

**Not checked:** whether the package works from another folder, and whether our simulator knows every instruction that this GCC uses. If the first fails, Claude asks again.

The next question is Q533.
