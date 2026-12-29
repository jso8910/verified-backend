# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## For phase B, the selection harness

### Q28. Groups of similar programs

The benchmark is Embench and TACLeBench, and [a whole group is either visible or hidden](decisions.md#test-programs). These are the proposed groups. They come from what the programs do, and from a comparison of how much code they share.

| Group | Embench | TACLeBench |
|---|---|---|
| State machine from the same generator | `statemate` | `statemate` |
| Petri net | `nsichneu` | `petrinet` |
| AES | `nettle-aes` | `rijndael_enc`, `rijndael_dec` |
| Cryptographic hashes | `md5sum`, `nettle-sha256` | `md5`, `sha` |
| ADPCM sound |  | `adpcm_enc`, `adpcm_dec`, `g723_enc` |
| GSM sound |  | `gsm_enc`, `gsm_dec` |
| Huffman coding | `huffbench` | `huff_enc`, `huff_dec` |
| Matrix multiplication | `matmult-int` | `matrix1` |
| Linear equations and matrix inversion | `ud` | `ludcmp`, `minver` |
| Sorting | `wikisort`, `sglib-combined` | `bsort`, `insertsort`, `bitonic`, `quicksort` |
| The same mathematics library |  | `cosf`, `cubic`, `isqrt` |
| Degrees and radians |  | `deg2rad`, `rad2deg` |
| Signal filters, and the transform that `edn` also has | `edn` | `fir2dim`, `iir`, `filterbank`, `lms`, `complex_updates`, `jfdctint` |
| Small recursive functions |  | `fac`, `recursion` |
| Parts of the same JPEG library |  | `cjpeg_transupp`, `cjpeg_wrbmp` |

The other 30 programs are groups of their own, so there are 45 groups for 76 programs:

- **Embench:** `aha-mont64`, `crc32`, `depthconv`, `picojpeg`, `qrduino`, `slre`, `tarfind`, `xgboost`
- **TACLeBench:** `lift`, `powerwindow`, `binarysearch`, `bitcount`, `countnegative`, `fft`, `pm`, `prime`, `st`, `ammunition`, `anagram`, `audiobeam`, `dijkstra`, `epic`, `fmref`, `h264_dec`, `mpeg2`, `ndes`, `susan`, `cover`, `duff`, `test3`

Three parallel programs of TACLeBench, `DEBIE`, `PapaBench` and `rosace`, are left out, because they are made of several tasks. `md5sum` runs only on little-endian ISAs.

Also recommended:

- Inside a group, the programs are first combined by their own geometric mean, so that each group counts once.
- The programs in `tests/c` do not count in the mean. They test correctness, and agents can still see their numbers.
- The hidden half is chosen once, for all ISAs and runs, after programs that are too slow were left out.

Blocks the choice of hidden programs, in phase B.

## For the first runs, step 5

### Q18. Models and repetitions

Put off by the designer on 29 December 2026: "let's worry about those experiments later". Which models write the rules in full runs, how often is each run repeated, and how are tokens weighted?

- Recommended: Sonnet 5.6 for every ISA, three times each, and Opus 5.6 three times on RV32IM to compare.
- Recommended weights, in proportion to prices: input 1, writing to the cache 1.25, reading from it 0.1, output 5. The current prices are checked first.

Blocks only step 5. Asked again with the proposal of the runs.
