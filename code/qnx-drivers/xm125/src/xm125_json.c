/* SPDX-License-Identifier: Apache-2.0 */
#include "xm125_json.h"

#include <errno.h>
#include <stdlib.h>
#include <string.h>

struct xj_p {
    struct xj_doc *d;
    const char *s;
    size_t len, pos;
};

static void ws(struct xj_p *p)
{
    while (p->pos < p->len) {
        char c = p->s[p->pos];
        if (c == ' ' || c == '\t' || c == '\n' || c == '\r')
            p->pos++;
        else
            break;
    }
}

static int32_t node(struct xj_p *p, uint8_t type)
{
    if (p->d->used >= XJ_MAX_NODES)
        return -1;
    int32_t i = p->d->used++;
    struct xj_node *n = &p->d->n[i];
    memset(n, 0, sizeof *n);
    n->type = type;
    n->next = -1;
    n->child = -1;
    return i;
}

static int32_t value(struct xj_p *p, int depth);

static int32_t string(struct xj_p *p)
{
    /* at the opening quote */
    p->pos++;
    size_t start = p->pos;
    while (p->pos < p->len) {
        unsigned char c = (unsigned char)p->s[p->pos];
        if (c == '"')
            break;
        if (c < 0x20)
            return -1;
        if (c == '\\') {
            p->pos++;
            if (p->pos >= p->len)
                return -1;
            char e = p->s[p->pos];
            if (e == 'u') {
                if (p->pos + 4 >= p->len)
                    return -1;
                for (int k = 1; k <= 4; k++) {
                    char h = p->s[p->pos + k];
                    if (!((h >= '0' && h <= '9') || (h >= 'a' && h <= 'f') || (h >= 'A' && h <= 'F')))
                        return -1;
                }
                p->pos += 4;
            } else if (!strchr("\"\\/bfnrt", e)) {
                return -1;
            }
        }
        p->pos++;
    }
    if (p->pos >= p->len)
        return -1;
    int32_t i = node(p, XJ_STR);
    if (i < 0)
        return -1;
    p->d->n[i].s = p->s + start;
    p->d->n[i].len = (uint32_t)(p->pos - start);
    p->pos++; /* closing quote */
    return i;
}

static int32_t number(struct xj_p *p)
{
    size_t start = p->pos;
    bool is_int = true;
    if (p->s[p->pos] == '-')
        p->pos++;
    if (p->pos >= p->len)
        return -1;
    if (p->s[p->pos] == '0') {
        p->pos++;
    } else if (p->s[p->pos] >= '1' && p->s[p->pos] <= '9') {
        while (p->pos < p->len && p->s[p->pos] >= '0' && p->s[p->pos] <= '9')
            p->pos++;
    } else {
        return -1;
    }
    if (p->pos < p->len && p->s[p->pos] == '.') {
        is_int = false;
        p->pos++;
        size_t d0 = p->pos;
        while (p->pos < p->len && p->s[p->pos] >= '0' && p->s[p->pos] <= '9')
            p->pos++;
        if (p->pos == d0)
            return -1;
    }
    if (p->pos < p->len && (p->s[p->pos] == 'e' || p->s[p->pos] == 'E')) {
        is_int = false;
        p->pos++;
        if (p->pos < p->len && (p->s[p->pos] == '+' || p->s[p->pos] == '-'))
            p->pos++;
        size_t d0 = p->pos;
        while (p->pos < p->len && p->s[p->pos] >= '0' && p->s[p->pos] <= '9')
            p->pos++;
        if (p->pos == d0)
            return -1;
    }
    char tmp[64];
    size_t n = p->pos - start;
    if (n >= sizeof tmp)
        return -1;
    memcpy(tmp, p->s + start, n);
    tmp[n] = 0;
    int32_t i = node(p, XJ_NUM);
    if (i < 0)
        return -1;
    struct xj_node *nd = &p->d->n[i];
    nd->s = p->s + start;
    nd->len = (uint32_t)n;
    nd->num = strtod(tmp, NULL);
    if (is_int) {
        errno = 0;
        long long v = strtoll(tmp, NULL, 10);
        if (errno == 0) {
            nd->is_int = true;
            nd->i64 = v;
        }
    }
    return i;
}

static bool lit(struct xj_p *p, const char *w)
{
    size_t n = strlen(w);
    if (p->pos + n > p->len || memcmp(p->s + p->pos, w, n) != 0)
        return false;
    p->pos += n;
    return true;
}

static int32_t container(struct xj_p *p, int depth, bool obj)
{
    int32_t me = node(p, obj ? XJ_OBJ : XJ_ARR);
    if (me < 0)
        return -1;
    p->pos++; /* '{' or '[' */
    ws(p);
    char close = obj ? '}' : ']';
    if (p->pos < p->len && p->s[p->pos] == close) {
        p->pos++;
        return me;
    }
    int32_t last = -1;
    for (;;) {
        ws(p);
        if (obj) {
            if (p->pos >= p->len || p->s[p->pos] != '"')
                return -1;
            int32_t k = string(p);
            if (k < 0)
                return -1;
            if (last < 0)
                p->d->n[me].child = k;
            else
                p->d->n[last].next = k;
            last = k;
            ws(p);
            if (p->pos >= p->len || p->s[p->pos] != ':')
                return -1;
            p->pos++;
        }
        int32_t v = value(p, depth + 1);
        if (v < 0)
            return -1;
        if (last < 0)
            p->d->n[me].child = v;
        else
            p->d->n[last].next = v;
        last = v;
        p->d->n[me].count++;
        ws(p);
        if (p->pos >= p->len)
            return -1;
        if (p->s[p->pos] == ',') {
            p->pos++;
            continue;
        }
        if (p->s[p->pos] == close) {
            p->pos++;
            return me;
        }
        return -1;
    }
}

static int32_t value(struct xj_p *p, int depth)
{
    if (depth > XJ_MAX_DEPTH)
        return -1;
    ws(p);
    if (p->pos >= p->len)
        return -1;
    char c = p->s[p->pos];
    if (c == '{')
        return container(p, depth, true);
    if (c == '[')
        return container(p, depth, false);
    if (c == '"')
        return string(p);
    if (c == '-' || (c >= '0' && c <= '9'))
        return number(p);
    int32_t i;
    if (lit(p, "true")) {
        if ((i = node(p, XJ_BOOL)) >= 0)
            p->d->n[i].b = true;
        return i;
    }
    if (lit(p, "false")) {
        if ((i = node(p, XJ_BOOL)) >= 0)
            p->d->n[i].b = false;
        return i;
    }
    if (lit(p, "null"))
        return node(p, XJ_NULL);
    return -1;
}

int32_t xj_parse(struct xj_doc *d, const char *text, size_t len)
{
    struct xj_p p = { d, text, len, 0 };
    d->used = 0;
    int32_t root = value(&p, 0);
    if (root < 0)
        return -1;
    ws(&p);
    if (p.pos != p.len)
        return -1;
    return root;
}

static int hexval(char h)
{
    if (h >= '0' && h <= '9')
        return h - '0';
    if (h >= 'a' && h <= 'f')
        return h - 'a' + 10;
    return h - 'A' + 10;
}

int xj_str(const struct xj_doc *d, int32_t i, char *out, size_t cap)
{
    if (i < 0 || d->n[i].type != XJ_STR || cap == 0)
        return -1;
    const char *s = d->n[i].s;
    uint32_t n = d->n[i].len;
    size_t o = 0;
    for (uint32_t k = 0; k < n; k++) {
        char c = s[k];
        if (c == '\\') {
            char e = s[++k];
            switch (e) {
            case 'b': c = '\b'; break;
            case 'f': c = '\f'; break;
            case 'n': c = '\n'; break;
            case 'r': c = '\r'; break;
            case 't': c = '\t'; break;
            case 'u': {
                int v = (hexval(s[k + 1]) << 12) | (hexval(s[k + 2]) << 8) | (hexval(s[k + 3]) << 4) | hexval(s[k + 4]);
                k += 4;
                c = (v > 0 && v < 0x80) ? (char)v : '?';
                break;
            }
            default: c = e; break; /* " \ / */
            }
        }
        if (o + 1 >= cap)
            return -1;
        out[o++] = c;
    }
    out[o] = 0;
    return (int)o;
}

bool xj_str_eq(const struct xj_doc *d, int32_t i, const char *text)
{
    char buf[256];
    if (xj_str(d, i, buf, sizeof buf) < 0)
        return false;
    return strcmp(buf, text) == 0;
}

int32_t xj_get(const struct xj_doc *d, int32_t obj, const char *key)
{
    if (obj < 0 || d->n[obj].type != XJ_OBJ)
        return -1;
    for (int32_t k = d->n[obj].child; k >= 0; k = d->n[d->n[k].next].next) {
        int32_t v = d->n[k].next;
        if (xj_str_eq(d, k, key))
            return v;
        if (v < 0)
            break;
    }
    return -1;
}

int32_t xj_at(const struct xj_doc *d, int32_t arr, uint32_t i)
{
    if (arr < 0 || d->n[arr].type != XJ_ARR || i >= d->n[arr].count)
        return -1;
    int32_t e = d->n[arr].child;
    while (i-- > 0 && e >= 0)
        e = d->n[e].next;
    return e;
}

bool xj_get_bool(const struct xj_doc *d, int32_t obj, const char *key, bool *out)
{
    int32_t v = xj_get(d, obj, key);
    if (v < 0 || d->n[v].type != XJ_BOOL)
        return false;
    *out = d->n[v].b;
    return true;
}

bool xj_get_num(const struct xj_doc *d, int32_t obj, const char *key, double *out)
{
    int32_t v = xj_get(d, obj, key);
    if (v < 0 || d->n[v].type != XJ_NUM)
        return false;
    *out = d->n[v].num;
    return true;
}

bool xj_get_i64(const struct xj_doc *d, int32_t obj, const char *key, int64_t *out)
{
    int32_t v = xj_get(d, obj, key);
    if (v < 0 || d->n[v].type != XJ_NUM || !d->n[v].is_int)
        return false;
    *out = d->n[v].i64;
    return true;
}

bool xj_get_u64(const struct xj_doc *d, int32_t obj, const char *key, uint64_t *out)
{
    int64_t v;
    if (!xj_get_i64(d, obj, key, &v) || v < 0)
        return false;
    *out = (uint64_t)v;
    return true;
}

bool xj_get_str(const struct xj_doc *d, int32_t obj, const char *key, char *out, size_t cap)
{
    return xj_str(d, xj_get(d, obj, key), out, cap) >= 0;
}
