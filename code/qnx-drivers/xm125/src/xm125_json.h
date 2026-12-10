/* SPDX-License-Identifier: Apache-2.0
 * A small JSON reader (RFC 8259) for the Exploration Server's header lines:
 * parses into a fixed array of nodes that point back into the input text. */
#ifndef XM125_JSON_H
#define XM125_JSON_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

enum xj_type { XJ_NULL = 0, XJ_BOOL, XJ_NUM, XJ_STR, XJ_ARR, XJ_OBJ };

struct xj_node {
    uint8_t type;
    bool b;          /* XJ_BOOL */
    bool is_int;     /* XJ_NUM written without fraction or exponent */
    int32_t next;    /* next sibling, -1 at the end */
    int32_t child;   /* first child (XJ_ARR, XJ_OBJ); objects alternate key, value */
    uint32_t count;  /* elements (XJ_ARR) or members (XJ_OBJ) */
    const char *s;   /* XJ_STR: raw text between the quotes (escapes not decoded); XJ_NUM: token */
    uint32_t len;
    double num;
    int64_t i64;     /* XJ_NUM with is_int */
};

#define XJ_MAX_NODES 1024
#define XJ_MAX_DEPTH 32

struct xj_doc {
    struct xj_node n[XJ_MAX_NODES];
    int32_t used;
};

/* Parse text[0..len) (one value, whitespace around allowed). Returns the root index or -1. */
int32_t xj_parse(struct xj_doc *d, const char *text, size_t len);

/* Member of an object by key, or -1. */
int32_t xj_get(const struct xj_doc *d, int32_t obj, const char *key);
/* Element i of an array, or -1. */
int32_t xj_at(const struct xj_doc *d, int32_t arr, uint32_t i);

/* Decode a string node into out (NUL-terminated). Non-ASCII \u escapes become '?'.
 * Returns the decoded length, or -1 if it does not fit or the node is not a string. */
int xj_str(const struct xj_doc *d, int32_t i, char *out, size_t cap);
/* String node equals the given text after decoding. */
bool xj_str_eq(const struct xj_doc *d, int32_t i, const char *text);

/* Typed getters on object members; return false when absent or of another type. */
bool xj_get_bool(const struct xj_doc *d, int32_t obj, const char *key, bool *out);
bool xj_get_num(const struct xj_doc *d, int32_t obj, const char *key, double *out);
bool xj_get_u64(const struct xj_doc *d, int32_t obj, const char *key, uint64_t *out);
bool xj_get_i64(const struct xj_doc *d, int32_t obj, const char *key, int64_t *out);
bool xj_get_str(const struct xj_doc *d, int32_t obj, const char *key, char *out, size_t cap);

#endif
