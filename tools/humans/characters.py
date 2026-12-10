"""
Character definitions for the Vigil human assets (pure data, no Blender).

Phenotype values are MakeHuman macro sliders (0..1). Age maps as in
MakeHuman: 0 -> 1 year, 0.1875 -> 11, 0.5 -> 25, 1 -> 90 years, linear
between, so  age_slider(a) = 0.5 + 0.5 * (a - 25) / 65  for a >= 25.
Gender: 0 female, 1 male. Assets are referenced by file name (MPFB looks
them up in its data dirs) and all come from CC0 MakeHuman packs.

Recolours are applied to the texture's luminance (fabric weave, folds and
seams stay; the dye changes), so a garment keeps its real texture detail.

Clothes are (asset, dye or None, surface kind, layer): layer 0 is worn next
to the skin, layer 1 over it (a jumper over trouser waistbands, trousers
over a tucked-in tee); outer layers sit further off the skin.
"""


def age_slider(years: float) -> float:
    """MakeHuman age macro for an age in years (>= 25)."""
    return min(1.0, 0.5 + 0.5 * (years - 25.0) / 65.0)


# Linear-light RGB dye colours (diffuse albedo; real dyed cotton sits at
# 0.03-0.5 linear, so these are kept in that range).
HEATHER = (0.30, 0.26, 0.36)
PALE_BLUE = (0.28, 0.38, 0.52)
SOFT_GREY = (0.20, 0.20, 0.22)
TEAL = (0.025, 0.20, 0.22)
NAVY = (0.022, 0.032, 0.085)
SILVER_HAIR = (0.40, 0.39, 0.37)
GREY_BROW = (0.20, 0.19, 0.18)
DARK_HAIR = (0.035, 0.024, 0.018)
SLIPPER = (0.13, 0.085, 0.075)
WHITE_SHOE = (0.62, 0.62, 0.60)
SAGE = (0.16, 0.22, 0.15)
TAUPE = (0.20, 0.17, 0.14)
BURGUNDY = (0.16, 0.03, 0.05)
CHARCOAL = (0.06, 0.06, 0.07)
LAVENDER = (0.30, 0.24, 0.40)

# Every character also names its sex (the stature table it is scaled by in
# vigil-body stature.rs) and its skin and hair tone, which pick its NIR
# surfaces (NIR_ALBEDO keys skin_<tone>, hair_<tone>; tools/humans/surfaces.py
# writes the per-mesh map into manifest.json) [D].
CHARACTERS = {
    "resident_female": {
        "role": "resident",
        "label": "Resident, female, 78",
        "sex": "female",
        "skin_tone": "light",
        "hair_tone": "silver",
        "age_years": 78,
        "height_m": 1.58,
        "phenotype": {
            "gender": 0.0,
            "age": age_slider(78),
            "muscle": 0.30,
            "weight": 0.62,
            "height": 0.40,
            "proportions": 0.45,
            "cupsize": 0.45,
            "firmness": 0.20,
            "race": {"caucasian": 1.0, "asian": 0.0, "african": 0.0},
        },
        "skin": "old_caucasian_female.mhmat",
        "eyes": "low-poly.mhclo",
        "eyebrows": ("eyebrow010.mhclo", GREY_BROW),
        "eyelashes": "eyelashes02.mhclo",
        "hair": ("toigo_curled_under_bob.mhclo", SILVER_HAIR),
        # Night wear: floral pyjama trousers (their own CC0 print, undyed)
        # under a soft knit jumper, felt slippers.
        "clothes": [
            ("toigo_harem_pants.mhclo", None, "cotton", 0),
            ("toigo_fisherman_sweater.mhclo", HEATHER, "cotton", 1),
            ("shoes02.mhclo", SLIPPER, "felt", 0),
        ],
    },
    "resident_male": {
        "role": "resident",
        "label": "Resident, male, 82",
        "sex": "male",
        "skin_tone": "light",
        "hair_tone": "silver",
        "age_years": 82,
        "height_m": 1.70,
        "phenotype": {
            "gender": 1.0,
            "age": age_slider(82),
            "muscle": 0.30,
            "weight": 0.55,
            "height": 0.45,
            "proportions": 0.45,
            "cupsize": 0.5,
            "firmness": 0.25,
            "race": {"caucasian": 1.0, "asian": 0.0, "african": 0.0},
        },
        "skin": "old_caucasian_male.mhmat",
        "eyes": "low-poly.mhclo",
        "eyebrows": ("eyebrow001.mhclo", GREY_BROW),
        "eyelashes": "eyelashes01.mhclo",
        "hair": ("short02.mhclo", SILVER_HAIR),
        # The tee is tucked in, so the trousers are the outer layer at the waist.
        "clothes": [
            ("toigo_basic_tucked_t-shirt.mhclo", PALE_BLUE, "cotton", 0),
            ("toigo_wool_pants.mhclo", SOFT_GREY, "cotton", 1),
            ("shoes02.mhclo", SLIPPER, "felt", 0),
        ],
    },
    "caregiver": {
        "role": "staff",
        "label": "Care worker, 34",
        "sex": "female",
        "skin_tone": "dark",
        "hair_tone": "dark",
        "age_years": 34,
        "height_m": 1.66,
        "phenotype": {
            "gender": 0.0,
            "age": age_slider(34),
            "muscle": 0.55,
            "weight": 0.50,
            "height": 0.55,
            "proportions": 0.55,
            "cupsize": 0.5,
            "firmness": 0.6,
            "race": {"caucasian": 0.0, "asian": 0.0, "african": 1.0},
        },
        "skin": "middleage_african_female.mhmat",
        "eyes": "low-poly.mhclo",
        "eyebrows": ("eyebrow006.mhclo", DARK_HAIR),
        "eyelashes": "eyelashes02.mhclo",
        "hair": ("ponytail01.mhclo", DARK_HAIR),
        # A care-home uniform: polo shirt worn over work trousers, real garment meshes.
        "clothes": [
            ("cortu_cargo_pants.mhclo", NAVY, "cotton", 0),
            ("namuhekam_male_polo_shirt.mhclo", TEAL, "cotton", 1),
            ("shoes06.mhclo", WHITE_SHOE, "leather", 0),
        ],
    },
    # More residents and staff so a care home of eight is not two faces
    # (audit M-13): ages, sexes, builds and ethnicities spread [D].
    "resident_female_2": {
        "role": "resident",
        "label": "Resident, female, 88",
        "sex": "female",
        "skin_tone": "light",
        "hair_tone": "silver",
        "age_years": 88,
        "height_m": 1.52,
        "phenotype": {
            "gender": 0.0,
            "age": age_slider(88),
            "muscle": 0.22,
            "weight": 0.42,
            "height": 0.30,
            "proportions": 0.42,
            "cupsize": 0.40,
            "firmness": 0.15,
            "race": {"caucasian": 0.0, "asian": 1.0, "african": 0.0},
        },
        "skin": "old_asian_female.mhmat",
        "eyes": "low-poly.mhclo",
        "eyebrows": ("eyebrow011.mhclo", GREY_BROW),
        "eyelashes": "eyelashes02.mhclo",
        "hair": ("bob02.mhclo", SILVER_HAIR),
        "clothes": [
            ("toigo_wool_pants.mhclo", TAUPE, "cotton", 0),
            ("toigo_fisherman_sweater.mhclo", SAGE, "cotton", 1),
            ("shoes02.mhclo", SLIPPER, "felt", 0),
        ],
    },
    "resident_male_2": {
        "role": "resident",
        "label": "Resident, male, 74",
        "sex": "male",
        "skin_tone": "dark",
        "hair_tone": "silver",
        "age_years": 74,
        "height_m": 1.72,
        "phenotype": {
            "gender": 1.0,
            "age": age_slider(74),
            "muscle": 0.40,
            "weight": 0.80,
            "height": 0.50,
            "proportions": 0.45,
            "cupsize": 0.5,
            "firmness": 0.30,
            "race": {"caucasian": 0.0, "asian": 0.0, "african": 1.0},
        },
        "skin": "old_african_male.mhmat",
        "eyes": "low-poly.mhclo",
        "eyebrows": ("eyebrow003.mhclo", GREY_BROW),
        "eyelashes": "eyelashes01.mhclo",
        "hair": ("short01.mhclo", SILVER_HAIR),
        "clothes": [
            ("toigo_wool_pants.mhclo", CHARCOAL, "cotton", 0),
            ("namuhekam_male_polo_shirt.mhclo", BURGUNDY, "cotton", 1),
            ("shoes02.mhclo", SLIPPER, "felt", 0),
        ],
    },
    "resident_female_3": {
        "role": "resident",
        "label": "Resident, female, 84",
        "sex": "female",
        "skin_tone": "dark",
        "hair_tone": "silver",
        "age_years": 84,
        "height_m": 1.56,
        "phenotype": {
            "gender": 0.0,
            "age": age_slider(84),
            "muscle": 0.28,
            "weight": 0.72,
            "height": 0.38,
            "proportions": 0.45,
            "cupsize": 0.55,
            "firmness": 0.20,
            "race": {"caucasian": 0.0, "asian": 0.0, "african": 1.0},
        },
        "skin": "old_african_female.mhmat",
        "eyes": "low-poly.mhclo",
        "eyebrows": ("eyebrow005.mhclo", GREY_BROW),
        "eyelashes": "eyelashes02.mhclo",
        "hair": ("afro01.mhclo", SILVER_HAIR),
        "clothes": [
            ("toigo_harem_pants.mhclo", None, "cotton", 0),
            ("joepal_crude_t-shirt_female.mhclo", LAVENDER, "cotton", 1),
            ("shoes02.mhclo", SLIPPER, "felt", 0),
        ],
    },
    "caregiver_male": {
        "role": "staff",
        "label": "Care worker, male, 45",
        "sex": "male",
        "skin_tone": "light",
        "hair_tone": "dark",
        "age_years": 45,
        "height_m": 1.78,
        "phenotype": {
            "gender": 1.0,
            "age": age_slider(45),
            "muscle": 0.60,
            "weight": 0.58,
            "height": 0.58,
            "proportions": 0.55,
            "cupsize": 0.5,
            "firmness": 0.55,
            "race": {"caucasian": 1.0, "asian": 0.0, "african": 0.0},
        },
        "skin": "middleage_caucasian_male.mhmat",
        "eyes": "low-poly.mhclo",
        "eyebrows": ("eyebrow002.mhclo", DARK_HAIR),
        "eyelashes": "eyelashes01.mhclo",
        "hair": ("short03.mhclo", DARK_HAIR),
        "clothes": [
            ("cortu_cargo_pants.mhclo", NAVY, "cotton", 0),
            ("namuhekam_male_polo_shirt.mhclo", TEAL, "cotton", 1),
            ("shoes06.mhclo", WHITE_SHOE, "leather", 0),
        ],
    },
    "caregiver_2": {
        "role": "staff",
        "label": "Care worker, 26",
        "sex": "female",
        "skin_tone": "light",
        "hair_tone": "dark",
        "age_years": 26,
        "height_m": 1.60,
        "phenotype": {
            "gender": 0.0,
            "age": age_slider(26),
            "muscle": 0.50,
            "weight": 0.45,
            "height": 0.45,
            "proportions": 0.55,
            "cupsize": 0.5,
            "firmness": 0.65,
            "race": {"caucasian": 0.0, "asian": 1.0, "african": 0.0},
        },
        "skin": "young_asian_female.mhmat",
        "eyes": "low-poly.mhclo",
        "eyebrows": ("eyebrow009.mhclo", DARK_HAIR),
        "eyelashes": "eyelashes02.mhclo",
        # A light bob: bob01 (4237 quads) left the far LOD no budget for the body.
        "hair": ("toigo_blunt_bob.mhclo", DARK_HAIR),
        "clothes": [
            ("cortu_cargo_pants.mhclo", NAVY, "cotton", 0),
            ("namuhekam_male_polo_shirt.mhclo", TEAL, "cotton", 1),
            ("shoes06.mhclo", WHITE_SHOE, "leather", 0),
        ],
    },
}

# Roughness by surface kind (glTF metallic-roughness, non-metal) [D].
ROUGHNESS = {"skin": 0.52, "cotton": 0.86, "felt": 0.92, "leather": 0.55, "hair": 0.42, "eyes": 0.15}

def _skin_nist(path=None):
    """The two skin albedos from tools/optics/skin_nist.json (GPU-RENDER's
    pinned tool, `python3 tools/optics/skin_nist.py --check`); no fallback:
    a missing file or key stops the build."""
    import json
    import os
    path = path or os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "optics", "skin_nist.json")
    with open(path) as fh:
        choices = json.load(fh)["choices"]
    return {key: float(choices[key]["albedo"]) for key in ("skin_light", "skin_dark")}


# NIR (850 nm) albedo for the IR renderer, a Lambertian reflectance per surface
# (tools/humans/surfaces.py writes it into manifest.json, vigil-optics reads it):
# - skin_light, skin_dark [M]: NIST's human skin reflectance reference data
#   (Cooksey CC, Allen DW, Tsai BK 2017, J Res NIST 122:26,
#   doi:10.6028/jres.122.026; data doi:10.18434/M38597, file sha256 in
#   skin_nist.json), 100 subjects, inside of the right forearm (a sun-protected
#   site: exposed face and hands may run a little darker, uncorrected),
#   8°/hemispherical total reflectance weighted by the SFH 4715AS emission;
#   the medians of the 20 lightest and of the 20 darkest skins (k=2
#   uncertainty 0.0048). Each character's skin_tone picks the key
#   (caregiver, resident_male_2 and resident_female_3 are dark).
# - the rest [D]: indicative values to be replaced by measured spectra
#   (fabric/hair from the camera vendor's application notes) before any claim.
NIR_ALBEDO = {**_skin_nist(), "cotton_dyed": 0.65, "felt": 0.55,
              "leather": 0.40, "hair_silver": 0.45, "hair_dark": 0.20, "eyes": 0.10}

# Triangle budgets per level of detail and file size budget (bytes).
#   lod0  close-ups (twin, resident page)
#   lod1  room views
#   lod2  care-home overviews: ten or more people at a distance
LOD_TRIANGLES = {"lod0": 25000, "lod1": 9000, "lod2": 2500}
# Meshes left out of a LOD (sub-pixel at that distance).
LOD_DROP = {"lod2": ("brows", "lashes")}
# LODs in which every mesh is decimated (hair cards and eyes too), not only body and clothes.
LOD_DECIMATE_ALL = ("lod2",)
# Longest texture side per LOD where it is smaller than the build's (far views need less).
LOD_TEXTURE_PX = {"lod2": 256}
# Fewest triangles a mesh keeps in a LOD, by surface kind (capped at its own count;
# tools/humans/lod_budget.py). Garments below it collapse and show the body through [D].
LOD_FLOOR_TRIS = {
    "lod0": {"cotton": 360, "felt": 360, "leather": 360},
    "lod1": {"cotton": 360, "felt": 360, "leather": 360},
    "lod2": {"cotton": 320, "felt": 160, "leather": 160, "hair": 220, "eyes": 40},
}
# Extra garment offset in the far LOD, where a coarse shell would let skin through [D].
LOD_EXTRA_INFLATE_M = 0.006
# Fewest triangles the body (skin) mesh keeps per LOD; check_assets fails below it,
# e.g. a hair asset so heavy that the decimator crushed the body [D].
LOD_SKIN_FLOOR_TRIS = {"lod1": 1200, "lod2": 800}
# The character skeleton.json (the shared rig at one reference size) is written from.
SKELETON_REFERENCE = "caregiver"
MAX_GLB_BYTES = 3_000_000
TEXTURE_PX = {"skin": 1024, "cloth": 1024, "hair": 1024, "small": 512}
