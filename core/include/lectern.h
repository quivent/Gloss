/* lectern.h: C ABI of lectern-core (protocol 1). SPECIFICATION.md §6.2.
 * A LecternDoc may be used by one thread at a time. Strings returned through
 * LecternStr are borrowed from the handle and stay valid until the next call
 * on the same handle. Functions return 0 on success or a negative code. */
#ifndef LECTERN_H
#define LECTERN_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif

typedef struct LecternDoc LecternDoc;
typedef struct { const uint8_t *ptr; size_t len; } LecternStr;

#define LECTERN_OK 0
#define LECTERN_E_INTERNAL (-1)
#define LECTERN_E_IO (-32000)
#define LECTERN_E_NOT_FOUND (-32001)
#define LECTERN_E_VERSION (-32002)
#define LECTERN_E_SYMLINK (-32003)
#define LECTERN_E_TOO_LARGE (-32004)
#define LECTERN_E_NOT_UTF8_PATH (-32005)
#define LECTERN_E_PROTOCOL (-32006)
#define LECTERN_OPS 1u
#define LECTERN_SKIP_FRONT_MATTER 2u
#define LECTERN_NO_TEXT 4u /* leave out markdown and refs (images stay when LECTERN_OPS is set) */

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
} LecternBlockInfo;

int  lectern_open(const char *path, LecternDoc **out);
void lectern_close(LecternDoc *d);
/* JSON ChangeSet, or len 0 when nothing changed. */
int  lectern_refresh(LecternDoc *d, LecternStr *changeset_json);
size_t lectern_block_count(const LecternDoc *d);
uint64_t lectern_version(const LecternDoc *d);
/* anchor: "top", "tail", "b-<id>", "o:<byte offset>", "i:<index>"; NULL = top.
 * max_bytes 0 = 60000. flags: LECTERN_OPS adds render ops per block. */
int  lectern_window(LecternDoc *d, const char *anchor, uint32_t before, uint32_t after,
                    uint32_t max_bytes, uint32_t flags, LecternStr *json);
/* Source bytes of one block, zero-copy from the snapshot. */
int  lectern_block_source(const LecternDoc *d, uint32_t id, LecternStr *bytes);
int  lectern_summary(LecternDoc *d, LecternStr *json);
int  lectern_outline(LecternDoc *d, uint32_t depth, LecternStr *json);
int  lectern_progress(LecternDoc *d, LecternStr *json);
int  lectern_search(LecternDoc *d, const char *query, uint32_t limit, LecternStr *json);
int  lectern_toggle_task(LecternDoc *d, uint32_t id, uint32_t item, bool done,
                         uint64_t expect_version, LecternStr *changeset_json);
/* Copies metadata of blocks [start, start+cap) into out; returns how many. */
size_t lectern_blocks(const LecternDoc *d, size_t start, LecternBlockInfo *out, size_t cap);
/* Row an anchor names (top, tail, b-<id>, h:<slug>, #<slug>, o:<offset>, i:<row>), or -1. */
int64_t lectern_resolve(const LecternDoc *d, const char *anchor);
/* Row of block id, or -1. */
int64_t lectern_find(const LecternDoc *d, uint32_t id);
/* key: status | owner | updated | progress. */
int  lectern_set_status(LecternDoc *d, const char *key, const char *value,
                        uint64_t expect_version, LecternStr *changeset_json);
/* Picks up seen marks other processes recorded (the pane, another window).
 * Returns blocks still unseen when anything changed, -1 when nothing did. */
int64_t lectern_sync_seen(LecternDoc *d);
/* Marks blocks seen (ids NULL = all). Returns blocks still unseen, or < 0. */
int64_t lectern_seen(LecternDoc *d, const uint32_t *ids, size_t n);
const char *lectern_error_message(int code);

#ifdef __cplusplus
}
#endif
#endif
