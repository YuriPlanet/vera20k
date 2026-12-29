"""Encoding-safe log and console output helpers for Spatial verification tools.

Only I/O and child-process text encoding live here. Subprocess outcomes,
structured JSON, test names, and gate decisions are never altered.
"""
import os
import sys


class LogWriteError(OSError):
    """Raised when the verification log cannot be written."""


def _stream_encoding(stream):
    return getattr(stream, "encoding", None) or "utf-8"


def write_console(text, stream=None):
    """Write text without assuming .buffer or .reconfigure exists.

    A stream whose encoding cannot represent a character (for example cp936
    and U+2714) receives a backslash-escaped fallback instead of raising
    UnicodeEncodeError. Streams such as io.StringIO need no extra attributes.
    """
    stream = sys.stdout if stream is None else stream
    encoding = _stream_encoding(stream)
    try:
        stream.write(text)
        flush = getattr(stream, "flush", None)
        if flush is not None:
            flush()
    except UnicodeEncodeError:
        safe = text.encode(encoding, errors="backslashreplace").decode(encoding, errors="replace")
        stream.write(safe)
        flush = getattr(stream, "flush", None)
        if flush is not None:
            flush()


def safe_print(*values, sep=" ", end="\n", file=None, flush=False):
    """A print() replacement whose console output is encoding-safe."""
    text = sep.join(str(value) for value in values) + end
    write_console(text, stream=file)


class LogWriter:
    """Write complete UTF-8 text to the log first, then mirror to console."""

    def __init__(self, log, console=None):
        self._log = log
        self._console = sys.stdout if console is None else console

    def write(self, text):
        try:
            self._log.write(text)
            self._log.flush()
        except (OSError, UnicodeError) as exc:
            raise LogWriteError(f"cannot write verification log: {exc}") from exc
        write_console(text, self._console)


def utf8_child_env(base=None, **updates):
    """Return a child environment with explicit UTF-8 Python stdio settings."""
    env = dict(os.environ if base is None else base)
    env["PYTHONUTF8"] = "1"
    env["PYTHONIOENCODING"] = "utf-8"
    for key, value in updates.items():
        if value is not None:
            env[key] = str(value)
    return env
