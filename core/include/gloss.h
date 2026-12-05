/* gloss.h: C ABI of gloss-core (protocol 1). SPECIFICATION.md §6.2.
 * A GlossDoc may be used by one thread at a time. Strings returned through
 * GlossStr are borrowed from the handle and stay valid until the next call
 * on the same handle. Functions return 0 on success or a negative code. */
#ifndef GLOSS_H
#define GLOSS_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif

typedef struct GlossDoc GlossDoc;
typedef struct { const uint8_t *ptr; size_t len; } GlossStr;

#define GLOSS_OK 0
#define GLOSS_E_INTERNAL (-1)
#define GLOSS_E_IO (-32000)
#define GLOSS_E_NOT_FOUND (-32001)
#define GLOSS_E_VERSION (-32002)
#define GLOSS_E_SYMLINK (-32003)
#define GLOSS_E_TOO_LARGE (-32004)
#define GLOSS_E_NOT_UTF8_PATH (-32005)
#define GLOSS_E_PROTOCOL (-32006)
#define GLOSS_OPS 1u
#define GLOSS_SKIP_FRONT_MATTER 2u
#define GLOSS_NO_TEXT 4u /* leave out markdown and refs (images stay when GLOSS_OPS is set) */

/* Per-block metadata for native layout. kind: 0 front_matter, 1 heading,
 * 2 paragraph, 3 fence, 4 indented_code, 5 list, 6 quote, 7 table, 8 break,
 * 9 html, 10 ref_def, 11 footnote. changed: 1 when not yet seen. */
typedef struct {
    uint32_t id;
    uint32_t len;
    uint8_t kind;
    uint8_t level;
    uint8_t changed;
    uint8_t tasks_done;
    uint32_t tasks_total;
    uint8_t cont;      /* 1: continuation chunk of an oversized block (fence/table/list...) */
    uint8_t _pad[3];
} GlossBlockInfo;

int  gloss_open(const char *path, GlossDoc **out);
void gloss_close(GlossDoc *d);
/* JSON ChangeSet, or len 0 when nothing changed. */
int  gloss_refresh(GlossDoc *d, GlossStr *changeset_json);
size_t gloss_block_count(const GlossDoc *d);
uint64_t gloss_version(const GlossDoc *d);
/* anchor: "top", "tail", "b-<id>", "o:<byte offset>", "i:<index>"; NULL = top.
 * max_bytes 0 = 60000. flags: GLOSS_OPS adds render ops per block. */
int  gloss_window(GlossDoc *d, const char *anchor, uint32_t before, uint32_t after,
                    uint32_t max_bytes, uint32_t flags, GlossStr *json);
/* Source bytes of one block, zero-copy from the snapshot. */
int  gloss_block_source(const GlossDoc *d, uint32_t id, GlossStr *bytes);
int  gloss_summary(GlossDoc *d, GlossStr *json);
int  gloss_outline(GlossDoc *d, uint32_t depth, GlossStr *json);
int  gloss_progress(GlossDoc *d, GlossStr *json);
int  gloss_search(GlossDoc *d, const char *query, uint32_t limit, GlossStr *json);
int  gloss_toggle_task(GlossDoc *d, uint32_t id, uint32_t item, bool done,
                         uint64_t expect_version, GlossStr *changeset_json);
/* Copies metadata of blocks [start, start+cap) into out; returns how many. */
size_t gloss_blocks(const GlossDoc *d, size_t start, GlossBlockInfo *out, size_t cap);
/* Row an anchor names (top, tail, b-<id>, h:<slug>, #<slug>, o:<offset>, i:<row>), or -1. */
int64_t gloss_resolve(const GlossDoc *d, const char *anchor);
/* Row of block id, or -1. */
int64_t gloss_find(const GlossDoc *d, uint32_t id);
/* key: status | owner | updated | progress. */
int  gloss_set_status(GlossDoc *d, const char *key, const char *value,
                        uint64_t expect_version, GlossStr *changeset_json);
/* Edits the source. at: GLOSS_EDIT_BLOCK replaces block id (empty text deletes
 * it), GLOSS_EDIT_AFTER inserts after block id, GLOSS_EDIT_TOP inserts at the
 * top after any front matter. text is UTF-8. Same checks as every write. */
#define GLOSS_EDIT_BLOCK 0
#define GLOSS_EDIT_AFTER 1
#define GLOSS_EDIT_TOP   2
int  gloss_edit(GlossDoc *d, uint32_t at, uint32_t id, const char *text,
                uint64_t expect_version, GlossStr *changeset_json);
/* Picks up seen marks other processes recorded (the pane, another window).
 * Returns blocks still unseen when anything changed, -1 when nothing did. */
int64_t gloss_sync_seen(GlossDoc *d);
/* Marks blocks seen (ids NULL = all). Returns blocks still unseen, or < 0. */
int64_t gloss_seen(GlossDoc *d, const uint32_t *ids, size_t n);
const char *gloss_error_message(int code);

#ifdef __cplusplus
}
#endif
#endif
