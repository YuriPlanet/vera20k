# Save compression

A VERA feature; the original game writes plain saves. It is off by default.

Set it in the options file (`VERA.INI`):

```ini
[VERA]
SaveCompression=yes   ; default no
```

Newly written saves keep their header in the clear — the Load page reads that
header straight from the file — and compress the rest of the snapshot with
zlib (DEFLATE level 1). A 50 MB save compresses to roughly 3.3 MB in a fraction
of a second.

- Saves written while the option is off stay byte-for-byte as before.
- Saves from an older build, and plain saves from another player, are still
  read with or without the option.
- Turning the option off makes later writes plain again; existing compressed
  saves are not rewritten.
