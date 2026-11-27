# Pencil2 Drawing regression captures

These are the retained native Drawing regression fixtures.

`public-replay` contains the translated target frame and both public replay receipts. The (6, 9) replay uses the shared [`origin-offset/bottom-1.zlib`](origin-offset/bottom-1.zlib) frame. `origin-offset` contains all four origin control frames and their receipt.

`mixed-drawing` contains the second frame and receipt for the same renderer replayed twice. `independent-drawing` contains two frames, the second geometry buffer, and its receipt for independently drawn objects. [`changed-input`](changed-input/) contains the second frame and native receipt for the transformed Fountain input.

The mixed and changed-input tests share the [independent first frame](independent-drawing/first.zlib). The independent test also uses the mixed receipt for the shared first-object setup.

The receipts retain capture provenance and hashes. The captures use synthetic Drawing inputs, ARM64 emulation, and a host Mesa framebuffer; they are not evidence of device or saved-note parity. The mixed capture uses a queue intervention and replays the same renderer, while the independent capture uses explicit native Update and Draw calls. These are retained captures, not fresh recaptures or standalone reproductions; their capture scripts and dependencies remain in `tools`.
