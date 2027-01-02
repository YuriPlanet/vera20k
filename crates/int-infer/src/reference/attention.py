"""Regenerate attention.tsv using integer arithmetic and unbounded sums."""
from math import isqrt


def trunc(a, b):
    return (-1 if a < 0 else 1) * (abs(a) // b)


def narrow(x):
    return max(-127, min(127, x))


def norm(pair):
    mean = trunc(sum(pair), 2)
    centered = [x - mean for x in pair]
    sigma = isqrt(sum(x*x for x in centered) // 2 + 1)
    return [trunc(2*x, sigma) for x in centered]


def product(a, b):
    return [sum(a[2*i+k]*b[2*k+j] for k in range(2))
            for i in range(2) for j in range(2)]


def probabilities(row, mask):
    valid = [x for x, m in zip(row, mask) if m]
    if not valid:
        return [0, 0]
    weights = [max(1, 256 >> (max(valid)-x)) if m else 0
               for x, m in zip(row, mask)]
    return [32767*w // sum(weights) for w in weights]


def chain(x, mask):
    linear = [narrow(v) for v in product(x, [1, 1, 1, -1])]
    q = norm(linear[:2]) + norm(linear[2:])
    kt = [q[i] for i in (0, 2, 1, 3)]
    scores = product(q, kt)
    p = probabilities(scores[:2], mask[:2]) + probabilities(scores[2:], mask[2:])
    av = [narrow((v + 16384) // 32768) for v in product(p, q)]
    return x + mask + linear + q + kt + scores + p + av


for features in ([2, 3, -2, -3], [-128, 127, 1, 0], [0, 0, 0, 0], [5, -1, 4, 2]):
    for flags in range(16):
        print(*chain(features, [-1 if flags & (1 << i) else 0 for i in range(4)]), sep="\t")
