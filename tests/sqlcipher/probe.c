/* The referee for encryption: runs SQL through a SQLCipher DLL (DB Browser for SQLite ships a
   32-bit one), so tests/sqlcipher.rs can check that phai-database's encrypted files are SQLCipher's
   and the other way round. Built for x86 by that test; nothing here is linked into the library.

   probe <sqlcipher.dll> <database> <key pragma value, or -> <sql>...
   Prints each row's values joined by '|' (NULL as NULL, blobs as X'hex'), one row a line, then
   "OK". On an error prints "ERROR: message" and exits with 2. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef struct sqlite3 sqlite3;
typedef struct sqlite3_stmt sqlite3_stmt;
typedef int (*open_v2_t)(const char *, sqlite3 **, int, const char *);
typedef int (*exec_t)(sqlite3 *, const char *, void *, void *, char **);
typedef int (*prepare_t)(sqlite3 *, const char *, int, sqlite3_stmt **, const char **);
typedef int (*step_t)(sqlite3_stmt *);
typedef int (*count_t)(sqlite3_stmt *);
typedef const unsigned char *(*text_t)(sqlite3_stmt *, int);
typedef const void *(*blob_t)(sqlite3_stmt *, int);
typedef int (*int_col_t)(sqlite3_stmt *, int);
typedef int (*finalize_t)(sqlite3_stmt *);
typedef const char *(*errmsg_t)(sqlite3 *);
typedef int (*close_t)(sqlite3 *);

static HMODULE dll;
static void *need(const char *name) {
    void *f = (void *)GetProcAddress(dll, name);
    if (!f) {
        printf("ERROR: %s not in the DLL\n", name);
        exit(2);
    }
    return f;
}

int main(int argc, char **argv) {
    if (argc < 4) {
        printf("ERROR: probe <dll> <db> <key|-> <sql>...\n");
        return 2;
    }
    dll = LoadLibraryExA(argv[1], NULL, LOAD_WITH_ALTERED_SEARCH_PATH);
    if (!dll) {
        printf("ERROR: can't load %s (%lu)\n", argv[1], GetLastError());
        return 2;
    }
    open_v2_t open_v2 = (open_v2_t)need("sqlite3_open_v2");
    exec_t exec = (exec_t)need("sqlite3_exec");
    prepare_t prepare = (prepare_t)need("sqlite3_prepare_v2");
    step_t step = (step_t)need("sqlite3_step");
    count_t count = (count_t)need("sqlite3_column_count");
    text_t text = (text_t)need("sqlite3_column_text");
    blob_t blob = (blob_t)need("sqlite3_column_blob");
    int_col_t bytes = (int_col_t)need("sqlite3_column_bytes");
    int_col_t type = (int_col_t)need("sqlite3_column_type");
    finalize_t finalize = (finalize_t)need("sqlite3_finalize");
    errmsg_t errmsg = (errmsg_t)need("sqlite3_errmsg");
    close_t close = (close_t)need("sqlite3_close");

    sqlite3 *db = NULL;
    if (open_v2(argv[2], &db, 0x06 /* READWRITE | CREATE */, NULL) != 0) {
        printf("ERROR: open: %s\n", db ? errmsg(db) : "?");
        return 2;
    }
    if (strcmp(argv[3], "-") != 0) {
        char pragma[512];
        _snprintf(pragma, sizeof pragma, "PRAGMA key = %s;", argv[3]);
        if (exec(db, pragma, NULL, NULL, NULL) != 0) {
            printf("ERROR: key: %s\n", errmsg(db));
            return 2;
        }
    }
    for (int i = 4; i < argc; i++) {
        const char *sql = argv[i];
        while (sql && *sql) {
            sqlite3_stmt *st = NULL;
            const char *tail = NULL;
            if (prepare(db, sql, -1, &st, &tail) != 0) {
                printf("ERROR: %s\n", errmsg(db));
                return 2;
            }
            if (!st) { sql = tail; continue; }
            int rc;
            while ((rc = step(st)) == 100 /* ROW */) {
                int n = count(st);
                for (int c = 0; c < n; c++) {
                    if (c) putchar('|');
                    switch (type(st, c)) {
                    case 5: fputs("NULL", stdout); break;
                    case 4: {
                        const unsigned char *b = blob(st, c);
                        int len = bytes(st, c);
                        fputs("X'", stdout);
                        for (int k = 0; k < len; k++) printf("%02X", b[k]);
                        putchar('\'');
                        break;
                    }
                    default: fputs((const char *)text(st, c), stdout);
                    }
                }
                putchar('\n');
            }
            if (rc != 101 /* DONE */) {
                printf("ERROR: %s\n", errmsg(db));
                finalize(st);
                return 2;
            }
            finalize(st);
            sql = tail;
        }
    }
    close(db);
    puts("OK");
    return 0;
}
