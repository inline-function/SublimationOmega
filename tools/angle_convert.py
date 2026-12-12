#!/usr/bin/env python3
"""Convert `p(args) = True` propositions to the angle form `p<args>`.

Only names in WHITELIST are converted. Arguments are copied verbatim and may
contain nested parentheses. `= False` is left untouched.
"""
import re
import sys

WHITELIST = {
    "myMem",
    "mySubset",
    "myFunctional",
    "myFunctional2",
    "myIndexIn",
    "myInductive",
}


def convert(text: str) -> tuple[str, int]:
    out = []
    i = 0
    n = len(text)
    changes = 0
    while i < n:
        m = re.match(r"([A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_][A-Za-z0-9_]*)*)\(", text[i:])
        if not m:
            out.append(text[i])
            i += 1
            continue
        name = m.group(1)
        short = name.rsplit(".", 1)[-1]
        if short not in WHITELIST:
            out.append(text[i])
            i += 1
            continue
        # find matching close paren
        j = i + len(name)
        assert text[j] == "("
        depth = 0
        k = j
        while k < n:
            if text[k] == "(":
                depth += 1
            elif text[k] == ")":
                depth -= 1
                if depth == 0:
                    break
            k += 1
        if k >= n:
            out.append(text[i])
            i += 1
            continue
        after = text[k + 1 :]
        tail = re.match(r"[ \t]*=[ \t]*True\b", after)
        if not tail:
            out.append(text[i])
            i += 1
            continue
        args = text[j + 1 : k]
        end = k + 1 + tail.end()
        out.append(f"{name}<{args}>")
        i = end
        changes += 1
    return "".join(out), changes


def main() -> None:
    if len(sys.argv) != 3:
        print("usage: angle_convert.py IN OUT", file=sys.stderr)
        sys.exit(2)
    src, dst = sys.argv[1], sys.argv[2]
    with open(src, "r", encoding="utf-8", newline="") as fh:
        text = fh.read()
    converted, changes = convert(text)
    with open(dst, "w", encoding="utf-8", newline="") as fh:
        fh.write(converted)
    print(f"{src}: {changes} conversions")


if __name__ == "__main__":
    main()