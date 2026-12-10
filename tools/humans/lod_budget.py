"""
Share a LOD's triangle budget among a figure's meshes (pure; tested in test_check_assets.py).

A single decimation ratio for every mesh destroys the low-poly ones: a pair
of trousers modelled in 392 triangles (its folds live in the normal map)
keeps ~35 at ratio 0.09 and the legs show through. So each mesh has a floor
(characters.LOD_FLOOR_TRIS, never above its own count) and the budget is
water-filled: meshes whose share would fall under their floor are fixed at
the floor, the rest share what is left at one common ratio.
"""


def share_budget(counts, floors, budget):
    """Decimation ratio per mesh name so the kept triangles fit `budget`.

    counts: triangles per mesh; floors: minimum triangles per mesh (missing = 0).
    Returns {name: ratio in (0, 1]}. If even the floors exceed the budget, the
    floors win (a figure with holes is worse than one over budget; the
    asset check then reports the overrun).
    """
    floor = {n: min(c, floors.get(n, 0)) for n, c in counts.items()}
    fixed, free = {}, {n for n, c in counts.items() if c > 0}
    ratio = 1.0
    while free:
        remaining = budget - sum(fixed.values())
        total = sum(counts[n] for n in free)
        ratio = min(1.0, max(0.0, remaining / total))
        bind = [n for n in free if counts[n] * ratio < floor[n]]
        if not bind:
            break
        for n in bind:
            fixed[n] = floor[n]
            free.discard(n)
    out = {}
    for n, c in counts.items():
        if c <= 0:
            out[n] = 1.0
        elif n in fixed:
            out[n] = fixed[n] / c
        else:
            out[n] = max(ratio, 1e-3)
    return out
