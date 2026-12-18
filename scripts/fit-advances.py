#!/usr/bin/env python3
"""Tabelas de avanço da Inter para `crates/tsuro/src/fit.rs`.

Use quando um peso novo entrar no chrome (hoje: Regular 400, Medium 500,
SemiBold 600). Imprime o bloco `const` pronto para colar em `fit.rs`.

    python3 -m venv /tmp/fv && /tmp/fv/bin/pip install fonttools
    /tmp/fv/bin/python scripts/fit-advances.py
"""

import sys
from fontTools.ttLib import TTFont

FONTS = "crates/tsuro/assets/fonts/"
WEIGHTS = [("ADV", "Inter-Regular.ttf"), ("ADV_MEDIUM", "Inter-Medium.ttf"), ("ADV_SEMIBOLD", "Inter-SemiBold.ttf")]
# Pontuação tipográfica usada em nome de arquivo, fora dos dois blocos.
TYPO = [0x2013, 0x2014, 0x2026]


def advances(path: str) -> dict[int, int]:
    font = TTFont(path)
    upem = font["head"].unitsPerEm
    assert upem == 2048, upem
    cmap = font.getBestCmap()
    hmtx = font["hmtx"]

    def adv(cp: int) -> int:
        name = cmap.get(cp)
        if name is None:
            return 0
        return hmtx[name][0]

    out = {}
    for cp in list(range(32, 127)) + list(range(0xA0, 0x100)) + TYPO:
        out[cp] = adv(cp)
    return out


def block(values: list[int], per_line: int = 14) -> str:
    lines = []
    for i in range(0, len(values), per_line):
        lines.append("    " + ", ".join(str(v) for v in values[i : i + per_line]) + ",")
    return "\n".join(lines)


def main() -> int:
    for const, filename in WEIGHTS:
        table = advances(FONTS + filename)
        ascii_ = [table[cp] for cp in range(32, 127)]
        latin1 = [table[cp] for cp in range(0xA0, 0x100)]
        typo = [(cp, table[cp]) for cp in TYPO]
        print(f"// {filename}")
        print(f"const {const}: [u16; 95] = [\n{block(ascii_)}\n];")
        suffix = "" if const == "ADV" else const.replace("ADV", "")
        print(f"const {const}_LATIN1: [u16; 96] = [\n{block(latin1)}\n];")
        print(f"const {const}_TYPO: [(u32, u16); 3] = [{', '.join(f'(0x{cp:04X}, {v})' for cp, v in typo)}];")
        print()
    return 0


if __name__ == "__main__":
    sys.exit(main())
