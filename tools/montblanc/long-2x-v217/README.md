# Montblanc 2× long-stroke controls

Twelve fresh synthetic Drawing/host-Mesa captures exercise 21–24 points at sizes 0.5, 1 and 2, reusing the unit-scale hook, zigzag, skipped-move and loop trajectories. The capture adapter supplies points and pressures without independently reading them back. All captured callback streams equal their corresponding unit-scale streams; the Rust regression checks every lane against the sampler.

The explicit 2× profile admits 21–24 points at sizes 0.5–2. All twelve candidates reduce union RGB absolute error versus generic fallback in SVG/resvg and direct PDF/MuPDF and PDFium while overcovering native support. Candidate SVGs are 913 KB–1.02 MB and PDFs 136–239 KB per stroke, versus roughly 2 KB generic exports. Intermediate sizes and arbitrary trajectories are extrapolations; saved-note, device, native-PDF and lifecycle parity remain unverified.

Rebuild and verify the retained receipt from the detached SDK revision below,
which matches its nine source pins and exporter lockfile. Run from the
repository root with the receipt's reader versions and locked Cargo
dependencies available locally. The command inherits your configured
`PYTHONPATH`.

```sh
reader_python="$PWD/.venv/bin/python"
replay_dir=$(mktemp -d /tmp/sdocx-montblanc-v217.XXXXXX)
git -c core.autocrlf=false -c core.eol=lf worktree add --detach \
    "$replay_dir/source" 2c9a712cbe7194d0fd098a63cbdb8a15a2119de1
mkdir "$replay_dir/native" "$replay_dir/export"
tar -xzf "$replay_dir/source/tools/montblanc/long-2x-v217/native.tar.gz" -C "$replay_dir/native"
(
    cd "$replay_dir/source"
    MB_CAPTURE_WORK="$replay_dir/native" MB_EXPORT_WORK="$replay_dir/export" \
        "$reader_python" tools/montblanc/long-2x-v217/compare.py rebuild-verify
)
```

The comparator verifies captured streams and frame hashes, selected source
pins, output hashes, reader versions and metrics. The pins cover selected
files in the build. Use `capture` with a fresh empty output directory to
acquire native controls. Temporary outputs are reproducible intermediates.
