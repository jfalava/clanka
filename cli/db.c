// What cli/db.blood needs of SQLCipher, one call per operation: Blood passes a
// slice as (pointer, length) and SQLite wants more of its callers than that.
#include "sqlite3.h"
#include <stddef.h>
#include <stdint.h>
#include <string.h>

int sqlite3_vec_init(sqlite3 *, char **, const sqlite3_api_routines *);

// Opens `path` with the key set and sqlite-vec registered. The handle comes
// back even when opening failed, for its message; NULL only without memory.
sqlite3 *clanka_db_open(const char *path, size_t path_len, const char *key, size_t key_len,
                        int32_t busy_ms, int32_t *rc) {
  char name[4096];
  sqlite3 *db = NULL;
  if (path_len >= sizeof name) {
    *rc = SQLITE_CANTOPEN;
    return NULL;
  }
  memcpy(name, path, path_len);
  name[path_len] = 0;
  *rc = sqlite3_auto_extension((void (*)(void))sqlite3_vec_init);
  if (*rc != SQLITE_OK) return NULL;
  *rc = sqlite3_open_v2(name, &db, SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE, NULL);
  if (*rc == SQLITE_OK) *rc = sqlite3_key(db, key, (int)key_len);
  if (*rc == SQLITE_OK) *rc = sqlite3_busy_timeout(db, busy_ms);
  if (*rc == SQLITE_OK) sqlite3_extended_result_codes(db, 1);
  return db;
}

void clanka_db_close(sqlite3 *db) { sqlite3_close_v2(db); }

// The last error's text into `out`; returns its whole length.
size_t clanka_db_error(sqlite3 *db, char *out, size_t cap) {
  const char *text = sqlite3_errmsg(db);
  size_t len = strlen(text);
  memcpy(out, text, len < cap ? len : cap);
  return len;
}

// Every statement in `sql`, which binds nothing and returns no rows.
int32_t clanka_db_exec(sqlite3 *db, const char *sql, size_t len) {
  const char *end = sql + len;
  while (sql < end) {
    sqlite3_stmt *stmt = NULL;
    int rc = sqlite3_prepare_v2(db, sql, (int)(end - sql), &stmt, &sql);
    if (rc != SQLITE_OK) return rc;
    if (stmt == NULL) continue; // a comment, or the space after the last one
    while ((rc = sqlite3_step(stmt)) == SQLITE_ROW) {
    }
    sqlite3_finalize(stmt);
    if (rc != SQLITE_DONE) return rc;
  }
  return SQLITE_OK;
}

sqlite3_stmt *clanka_db_prepare(sqlite3 *db, const char *sql, size_t len, int32_t *rc) {
  sqlite3_stmt *stmt = NULL;
  *rc = sqlite3_prepare_v2(db, sql, (int)len, &stmt, NULL);
  return stmt;
}

int32_t clanka_db_bind_null(sqlite3_stmt *s, int32_t at) { return sqlite3_bind_null(s, at); }
int32_t clanka_db_bind_int(sqlite3_stmt *s, int32_t at, int64_t v) { return sqlite3_bind_int64(s, at, v); }
int32_t clanka_db_bind_real(sqlite3_stmt *s, int32_t at, double v) { return sqlite3_bind_double(s, at, v); }
// An empty slice may come as NULL, which SQLite would bind as NULL.
int32_t clanka_db_bind_text(sqlite3_stmt *s, int32_t at, const char *v, size_t len) {
  return sqlite3_bind_text64(s, at, len ? v : "", len, SQLITE_TRANSIENT, SQLITE_UTF8);
}
int32_t clanka_db_bind_blob(sqlite3_stmt *s, int32_t at, const uint8_t *v, size_t len) {
  return sqlite3_bind_blob64(s, at, len ? (const void *)v : "", len, SQLITE_TRANSIENT);
}
int32_t clanka_db_bind_count(sqlite3_stmt *s) { return sqlite3_bind_parameter_count(s); }

int32_t clanka_db_step(sqlite3_stmt *s) { return sqlite3_step(s); }
void clanka_db_finalize(sqlite3_stmt *s) { sqlite3_finalize(s); }
int32_t clanka_db_columns(sqlite3_stmt *s) { return sqlite3_column_count(s); }
int32_t clanka_db_type(sqlite3_stmt *s, int32_t i) { return sqlite3_column_type(s, i); }
int64_t clanka_db_int(sqlite3_stmt *s, int32_t i) { return sqlite3_column_int64(s, i); }
double clanka_db_real(sqlite3_stmt *s, int32_t i) { return sqlite3_column_double(s, i); }
size_t clanka_db_bytes(sqlite3_stmt *s, int32_t i) { return (size_t)sqlite3_column_bytes(s, i); }
void clanka_db_copy(sqlite3_stmt *s, int32_t i, uint8_t *out, size_t cap) {
  size_t len = (size_t)sqlite3_column_bytes(s, i);
  if (len) memcpy(out, sqlite3_column_blob(s, i), len < cap ? len : cap);
}

int32_t clanka_db_in_transaction(sqlite3 *db) { return !sqlite3_get_autocommit(db); }
int64_t clanka_db_last_id(sqlite3 *db) { return sqlite3_last_insert_rowid(db); }
int64_t clanka_db_changes(sqlite3 *db) { return sqlite3_changes64(db); }
