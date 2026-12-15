//! Hand-written LLVM IR runtime used by the generated module.
//!
//! Value representation (one i64 word per language value):
//!   * Int/Nat: `(n << 3) | 0`, payload range [-2^60, 2^60-1].
//!   * Str: pointer to a headered buffer (`i64 1` header, then bytes),
//!     tagged `| 1`.
//!   * Fun (closures): pointer tagged `| 2`.
//!   * Heap (structs, tuples, trait objects, dicts, IO thunks, Rat,
//!     closures): pointer tagged `| 3`, first word is a kind constant.
//!   * Bool: false = 4, true = 5. Null = 6.
//!
//! Heap words are `calloc`ed and never freed (process-lifetime arena
//! semantics via malloc; see crate README).

pub const RUNTIME_GLOBALS: &str = r#"
@.fmt_int = private unnamed_addr constant [4 x i8] c"%ld\00"
@.fmt_rat = private unnamed_addr constant [8 x i8] c"%ld/%ld\00"
@.fmt_f64 = private unnamed_addr constant [6 x i8] c"%.15g\00"
@.str_true = private unnamed_addr constant [13 x i8] c"\01\00\00\00\00\00\00\00true\00", align 16
@.str_false = private unnamed_addr constant [14 x i8] c"\01\00\00\00\00\00\00\00false\00", align 16
@.str_null = private unnamed_addr constant [13 x i8] c"\01\00\00\00\00\00\00\00null\00", align 16
@.str_obj = private unnamed_addr constant [24 x i8] c"\01\00\00\00\00\00\00\00[object Object]\00", align 16
@.empty_str = private unnamed_addr constant [9 x i8] c"\01\00\00\00\00\00\00\00\00", align 16
@.str_comma = private unnamed_addr constant [10 x i8] c"\01\00\00\00\00\00\00\00,\00", align 16
@.match_fail_msg = private unnamed_addr constant [27 x i8] c"Error: non-exhaustive when\00"
@.div_zero_msg = private unnamed_addr constant [29 x i8] c"RangeError: Division by zero\00"
@.overflow_msg = private unnamed_addr constant [43 x i8] c"RangeError: integer overflow (i64 payload)\00"
@.timeout_msg = private unnamed_addr constant [16 x i8] c"\01\00\00\00\00\00\00\00timeout\00", align 16
@.cancelled_msg = private unnamed_addr constant [18 x i8] c"\01\00\00\00\00\00\00\00cancelled\00", align 16
@.not_cancelable_msg = private unnamed_addr constant [33 x i8] c"\01\00\00\00\00\00\00\00action is not cancelable\00", align 16
@.no_actions_msg = private unnamed_addr constant [19 x i8] c"\01\00\00\00\00\00\00\00no actions\00", align 16
@.not_listening_msg = private unnamed_addr constant [32 x i8] c"\01\00\00\00\00\00\00\00server is not listening\00", align 16
@.not_readable_msg = private unnamed_addr constant [39 x i8] c"\01\00\00\00\00\00\00\00stream is not open for reading\00", align 16
@.not_writable_msg = private unnamed_addr constant [39 x i8] c"\01\00\00\00\00\00\00\00stream is not open for writing\00", align 16
@.bad_io_msg = private unnamed_addr constant [20 x i8] c"Error: bad IO thunk\00"
@.tls_fail_msg = private unnamed_addr constant [29 x i8] c"\01\00\00\00\00\00\00\00tls handshake failed\00", align 16
@.net_fail_msg = private unnamed_addr constant [22 x i8] c"\01\00\00\00\00\00\00\00network error\00", align 16
@.lit_true = private unnamed_addr constant [13 x i8] c"\01\00\00\00\00\00\00\00true\00", align 16
@.lit_false = private unnamed_addr constant [14 x i8] c"\01\00\00\00\00\00\00\00false\00", align 16
@.lit_null = private unnamed_addr constant [13 x i8] c"\01\00\00\00\00\00\00\00null\00", align 16
@.lit_arr_open = private unnamed_addr constant [10 x i8] c"\01\00\00\00\00\00\00\00[\00", align 16
@.lit_arr_close = private unnamed_addr constant [10 x i8] c"\01\00\00\00\00\00\00\00]\00", align 16
@.lit_obj_open = private unnamed_addr constant [10 x i8] c"\01\00\00\00\00\00\00\00{\00", align 16
@.lit_obj_close = private unnamed_addr constant [10 x i8] c"\01\00\00\00\00\00\00\00}\00", align 16
@.lit_colon = private unnamed_addr constant [10 x i8] c"\01\00\00\00\00\00\00\00:\00", align 16
@.lit_comma = private unnamed_addr constant [10 x i8] c"\01\00\00\00\00\00\00\00,\00", align 16
@.bind_msg = private unnamed_addr constant [12 x i8] c"bind failed\00"
@.listen_msg = private unnamed_addr constant [14 x i8] c"listen failed\00"
@.conn_msg = private unnamed_addr constant [15 x i8] c"connect failed\00"
@.gai_msg = private unnamed_addr constant [19 x i8] c"getaddrinfo failed\00"
@.accept_msg = private unnamed_addr constant [14 x i8] c"accept failed\00"
@.timeout_c = private unnamed_addr constant [8 x i8] c"timeout\00"
@.cancelled_c = private unnamed_addr constant [10 x i8] c"cancelled\00"
@.not_cancelable_c = private unnamed_addr constant [25 x i8] c"action is not cancelable\00"
@.noactions_c = private unnamed_addr constant [11 x i8] c"no actions\00"
@.notlisten_c = private unnamed_addr constant [24 x i8] c"server is not listening\00"
@.notreadable_c = private unnamed_addr constant [31 x i8] c"stream is not open for reading\00"
@.notwritable_c = private unnamed_addr constant [31 x i8] c"stream is not open for writing\00"
@.tlsfail_c = private unnamed_addr constant [21 x i8] c"tls handshake failed\00"
@.netfail_c = private unnamed_addr constant [14 x i8] c"network error\00"
@.mode_cert = private unnamed_addr constant [2 x i8] c"r\00"
@.hexdg = private unnamed_addr constant [17 x i8] c"0123456789abcdef\00"
@.rand_state = private global i64 88172645463325252
@.dummy = private global i64 0
@.line_buf = private global ptr null
@.line_cap = private global i64 0
@.io_failed = thread_local global i64 0
@.io_err = thread_local global i64 0
@.scope_cur = thread_local global i64 0
@.rt_net_err = thread_local global i64 0
@.rt_last_eof = thread_local global i64 0
@.json_ptr = thread_local global ptr null
@.json_pos = thread_local global i64 0
@.json_len = thread_local global i64 0
@.json_err = thread_local global i64 0
@rt_streams = private global [512 x [6 x i64]] zeroinitializer
@rt_stream_next = private global i64 1
@rt_servers = private global [128 x [6 x i64]] zeroinitializer
@rt_server_next = private global i64 1
@.rc_allocs = private global i64 0
@.rc_trace_env = private unnamed_addr constant [14 x i8] c"SUBL_RC_TRACE\00"
@.rc_fmt = private unnamed_addr constant [32 x i8] c"RC trace: allocs=%ld frees=%ld\0A\00"
"#;

pub const RUNTIME: &str = r#"
declare ptr @malloc(i64)
declare ptr @calloc(i64, i64)
declare ptr @getenv(ptr)
declare ptr @realloc(ptr, i64)
declare void @free(ptr)
declare i64 @strlen(ptr)
declare i32 @strcmp(ptr, ptr)
declare ptr @memcpy(ptr, ptr, i64)
declare ptr @memset(ptr, i32, i64)
declare i32 @printf(ptr, ...)
declare i32 @puts(ptr)
declare i32 @snprintf(ptr, i64, ptr, ...)
declare i64 @getline(ptr, ptr, ptr)
declare void @exit(i32)
declare i64 @open(ptr, i32, ...)
declare i64 @read(i64, ptr, i64)
declare i64 @write(i64, ptr, i64)
declare i32 @close(i64)
declare i32 @fclose(ptr)
declare i64 @fread(ptr, i64, i64, ptr)
declare ptr @__errno_location()
declare ptr @strerror(i32)
declare i32 @clock_gettime(i32, ptr)
declare i32 @nanosleep(ptr, ptr)
declare i32 @getpid()
declare double @strtod(ptr, ptr)
@stdin = external global ptr
@stderr = external global ptr
declare i64 @fwrite(ptr, i64, i64, ptr)
declare i32 @socket(i32, i32, i32)
declare i32 @connect(i32, ptr, i32)
declare i32 @bind(i32, ptr, i32)
declare i32 @listen(i32, i32)
declare i32 @accept(i32, ptr, ptr)
declare i32 @getsockname(i32, ptr, ptr)
declare i32 @setsockopt(i32, i32, i32, ptr, i32)
declare i32 @getsockopt(i32, i32, i32, ptr, ptr)
declare i32 @shutdown(i32, i32)
declare i32 @fcntl(i32, i32, i32)
declare i32 @poll(ptr, i64, i32)
declare i32 @getaddrinfo(ptr, ptr, ptr, ptr)
declare void @freeaddrinfo(ptr)
declare i32 @pthread_create(ptr, ptr, ptr, ptr)
declare i32 @pthread_join(i64, ptr)
declare i32 @pthread_cancel(i64)
declare ptr @TLS_client_method()
declare ptr @TLS_server_method()
declare ptr @SSL_CTX_new(ptr)
declare void @SSL_CTX_free(ptr)
declare ptr @SSL_new(ptr)
declare void @SSL_free(ptr)
declare i32 @SSL_set_fd(ptr, i32)
declare i32 @SSL_connect(ptr)
declare i32 @SSL_accept(ptr)
declare i64 @SSL_read(ptr, ptr, i64)
declare i64 @SSL_write(ptr, ptr, i64)
declare i32 @SSL_shutdown(ptr)
declare i32 @SSL_CTX_set_default_verify_paths(ptr)
declare i32 @SSL_CTX_load_verify_locations(ptr, ptr, ptr)
declare void @SSL_CTX_set_verify(ptr, i32, ptr)
declare i32 @SSL_CTX_use_certificate_file(ptr, ptr, i32)
declare i32 @SSL_CTX_use_PrivateKey_file(ptr, ptr, i32)
declare ptr @BIO_new_mem_buf(ptr, i32)
declare void @BIO_free(ptr)
declare i32 @SSL_CTX_use_certificate_bio(ptr, ptr)
declare i32 @SSL_CTX_use_PrivateKey_bio(ptr, ptr)
declare ptr @SSL_CTX_get_cert_store(ptr)
declare ptr @PEM_read_bio_X509(ptr, ptr, ptr, ptr)
declare i32 @X509_STORE_add_cert(ptr, ptr)
declare void @X509_free(ptr)
declare i64 @ERR_get_error()
declare ptr @ERR_reason_error_string(i64)

; ---------- traps ----------
define void @rt_trap_msg(ptr %m) {
entry:
  %l = call i64 @strlen(ptr %m)
  %se = load ptr, ptr @stderr
  %w = call i64 @fwrite(ptr %m, i64 1, i64 %l, ptr %se)
  %nl = alloca i8
  store i8 10, ptr %nl
  %w2 = call i64 @fwrite(ptr %nl, i64 1, i64 1, ptr %se)
  call void @exit(i32 1)
  unreachable
}
define void @rt_trap_word(i64 %w) {
entry:
  %p = call ptr @rt_str_data(i64 %w)
  call void @rt_trap_msg(ptr %p)
  unreachable
}
define void @rt_match_fail() {
entry:
  call void @rt_trap_msg(ptr @.match_fail_msg)
  unreachable
}
define void @rt_div_zero() {
entry:
  call void @rt_trap_msg(ptr @.div_zero_msg)
  unreachable
}
define void @rt_overflow() {
entry:
  call void @rt_trap_msg(ptr @.overflow_msg)
  unreachable
}

; ---------- basic word helpers ----------
define i64 @rt_unbox(i64 %w) {
entry:
  %r = ashr i64 %w, 3
  ret i64 %r
}
define i64 @rt_tag_int(i64 %n) {
entry:
  %hi = icmp sgt i64 %n, 1152921504606846975
  %lo = icmp slt i64 %n, -1152921504606846976
  %bad = or i1 %hi, %lo
  br i1 %bad, label %ovf, label %ok
ovf:
  call void @rt_overflow()
  unreachable
ok:
  %r = shl i64 %n, 3
  ret i64 %r
}
define i64 @rt_int_from_u64(i64 %bits) {
entry:
  %bad = icmp ugt i64 %bits, 1152921504606846975
  br i1 %bad, label %ovf, label %ok
ovf:
  call void @rt_overflow()
  unreachable
ok:
  %r = shl i64 %bits, 3
  ret i64 %r
}
define i1 @rt_is_int_tag(i64 %w) {
entry:
  %t = and i64 %w, 7
  %r = icmp eq i64 %t, 0
  ret i1 %r
}
define i1 @rt_is_str_tag(i64 %w) {
entry:
  %t = and i64 %w, 7
  %r = icmp eq i64 %t, 1
  ret i1 %r
}
define i1 @rt_is_heap_tag(i64 %w) {
entry:
  %t = and i64 %w, 7
  %r = icmp eq i64 %t, 3
  ret i1 %r
}
define i64 @rt_bool_word(i64 %c) {
entry:
  %t = icmp ne i64 %c, 0
  %r = select i1 %t, i64 5, i64 4
  ret i64 %r
}
define ptr @rt_ptr_of(i64 %w) {
entry:
  %m = and i64 %w, -8
  %p = inttoptr i64 %m to ptr
  ret ptr %p
}
define i64 @rt_alloc_words(i64 %n) {
entry:
  %sz = mul i64 %n, 8
  %n1 = add i64 %n, 1 ; +1 word for rc header
  %p = call ptr @calloc(i64 %n1, i64 8)
  %old = load i64, ptr @.rc_allocs
  %new = add i64 %old, 1
  store i64 %new, ptr @.rc_allocs
  %i = ptrtoint ptr %p to i64
  %r = or i64 %i, 3
  ret i64 %r
}
define i64 @rt_load_word(i64 %w, i64 %idx) {
entry:
  %p = call ptr @rt_ptr_of(i64 %w)
  %off = mul i64 %idx, 8
  %g = getelementptr i8, ptr %p, i64 %off
  %v = load i64, ptr %g
  ret i64 %v
}
define void @rt_store_word(i64 %w, i64 %idx, i64 %v) {
entry:
  %p = call ptr @rt_ptr_of(i64 %w)
  %off = mul i64 %idx, 8
  %g = getelementptr i8, ptr %p, i64 %off
  store i64 %v, ptr %g
  ret void
}
define i64 @rt_kind(i64 %w) {
entry:
  %r = call i64 @rt_load_word(i64 %w, i64 0)
  ret i64 %r
}
; Reference-count helpers.  The rc word lives after the object's fields
; (the allocator reserves one extra word); generated code currently starts
; every heap object at rc=1 and does not emit retain/release calls because
; values are immutable and the runtime is single-threaded.  These entry
; points are kept so tracing / future ownership passes can call them.
define i64 @rt_rc(i64 %w) {
entry:
  ret i64 1
}
define void @rt_retain(i64 %w) {
entry:
  ret void
}
define void @rt_release(i64 %w) {
entry:
  ret void
}
define void @rt_rc_report() {
entry:
  %p = call ptr @getenv(ptr @.rc_trace_env)
  %isnull = icmp eq ptr %p, null
  br i1 %isnull, label %done, label %print
print:
  %n = load i64, ptr @.rc_allocs
  %r = call i32 (ptr, ...) @printf(ptr @.rc_fmt, i64 %n, i64 0)
  br label %done
done:
  ret void
}
define i64 @rt_make_struct0(i64 %kind) {
entry:
  %o = call i64 @rt_alloc_words(i64 1)
  call void @rt_store_word(i64 %o, i64 0, i64 %kind)
  ret i64 %o
}
define i64 @rt_make_struct1(i64 %kind, i64 %a) {
entry:
  %o = call i64 @rt_alloc_words(i64 2)
  call void @rt_store_word(i64 %o, i64 0, i64 %kind)
  call void @rt_store_word(i64 %o, i64 1, i64 %a)
  ret i64 %o
}
define i64 @rt_make_struct2(i64 %kind, i64 %a, i64 %b) {
entry:
  %o = call i64 @rt_alloc_words(i64 3)
  call void @rt_store_word(i64 %o, i64 0, i64 %kind)
  call void @rt_store_word(i64 %o, i64 1, i64 %a)
  call void @rt_store_word(i64 %o, i64 2, i64 %b)
  ret i64 %o
}
define i64 @rt_alloc_array(i64 %n) {
entry:
  %sz = add i64 %n, 1
  %o = call i64 @rt_alloc_words(i64 %sz)
  call void @rt_store_word(i64 %o, i64 0, i64 3000017)
  call void @rt_store_word(i64 %o, i64 1, i64 %n)
  ret i64 %o
}
define i64 @rt_array_len(i64 %arr) {
entry:
  %r = call i64 @rt_load_word(i64 %arr, i64 1)
  ret i64 %r
}
define i64 @rt_array_get(i64 %arr, i64 %i) {
entry:
  %j = add i64 %i, 2
  %r = call i64 @rt_load_word(i64 %arr, i64 %j)
  ret i64 %r
}
define void @rt_array_set(i64 %arr, i64 %i, i64 %v) {
entry:
  %j = add i64 %i, 2
  call void @rt_store_word(i64 %arr, i64 %j, i64 %v)
  ret void
}
define i64 @rt_list_from_array(i64 %arr, i64 %nilTag, i64 %consTag) {
entry:
  %len = call i64 @rt_array_len(i64 %arr)
  %nilobj = call i64 @rt_make_struct0(i64 %nilTag)
  %i0 = sub i64 %len, 1
  br label %loop
loop:
  %i = phi i64 [ %i0, %entry ], [ %inext, %body ]
  %acc = phi i64 [ %nilobj, %entry ], [ %cons, %body ]
  %done = icmp slt i64 %i, 0
  br i1 %done, label %exit, label %body
body:
  %v = call i64 @rt_array_get(i64 %arr, i64 %i)
  %cons = call i64 @rt_make_struct2(i64 %consTag, i64 %v, i64 %acc)
  %inext = sub i64 %i, 1
  br label %loop
exit:
  ret i64 %acc
}

; ---------- strings ----------
define ptr @rt_str_data(i64 %w) {
entry:
  %p = call ptr @rt_ptr_of(i64 %w)
  %d = getelementptr i8, ptr %p, i64 8
  ret ptr %d
}
define i64 @rt_str_from_buf(ptr %buf, i64 %len) {
entry:
  %sz = add i64 %len, 9
  %b = call ptr @malloc(i64 %sz)
  store i64 1, ptr %b
  %d = getelementptr i8, ptr %b, i64 8
  %c = call ptr @memcpy(ptr %d, ptr %buf, i64 %len)
  %e = getelementptr i8, ptr %d, i64 %len
  store i8 0, ptr %e
  %i = ptrtoint ptr %b to i64
  %r = or i64 %i, 1
  ret i64 %r
}
define i64 @rt_str_from_cstr(ptr %s) {
entry:
  %l = call i64 @strlen(ptr %s)
  %r = call i64 @rt_str_from_buf(ptr %s, i64 %l)
  ret i64 %r
}
define i64 @rt_empty_word() {
entry:
  %i = ptrtoint ptr @.empty_str to i64
  %r = or i64 %i, 1
  ret i64 %r
}
define void @rt_print_str(i64 %s) {
entry:
  %d = call ptr @rt_str_data(i64 %s)
  %r = call i32 @puts(ptr %d)
  ret void
}
define i64 @rt_str_concat(i64 %a, i64 %b) {
entry:
  %pa = call ptr @rt_str_data(i64 %a)
  %pb = call ptr @rt_str_data(i64 %b)
  %la = call i64 @strlen(ptr %pa)
  %lb = call i64 @strlen(ptr %pb)
  %sum = add i64 %la, %lb
  %sz = add i64 %sum, 9
  %buf0 = call ptr @malloc(i64 %sz)
  store i64 1, ptr %buf0
  %buf = getelementptr i8, ptr %buf0, i64 8
  %c1 = call ptr @memcpy(ptr %buf, ptr %pa, i64 %la)
  %tail = getelementptr i8, ptr %buf, i64 %la
  %c2 = call ptr @memcpy(ptr %tail, ptr %pb, i64 %lb)
  %end = getelementptr i8, ptr %buf, i64 %sum
  store i8 0, ptr %end
  %out = ptrtoint ptr %buf0 to i64
  %r = or i64 %out, 1
  ret i64 %r
}
define i32 @rt_str_cmp(i64 %a, i64 %b) {
entry:
  %pa = call ptr @rt_str_data(i64 %a)
  %pb = call ptr @rt_str_data(i64 %b)
  %r = call i32 @strcmp(ptr %pa, ptr %pb)
  ret i32 %r
}
define i64 @rt_utf8_len_at(ptr %p, i64 %pos) {
entry:
  %g = getelementptr i8, ptr %p, i64 %pos
  %b = load i8, ptr %g
  %u = zext i8 %b to i64
  %is4 = icmp uge i64 %u, 240
  br i1 %is4, label %l4, label %c3
l4:
  ret i64 4
c3:
  %is3 = icmp uge i64 %u, 224
  br i1 %is3, label %l3, label %c2
l3:
  ret i64 3
c2:
  %is2 = icmp uge i64 %u, 192
  br i1 %is2, label %l2, label %c1
l2:
  ret i64 2
c1:
  ret i64 1
}
define i64 @rt_utf8_cp_at(ptr %p, i64 %pos) {
entry:
  %g = getelementptr i8, ptr %p, i64 %pos
  %b0 = load i8, ptr %g
  %u0 = zext i8 %b0 to i64
  %len = call i64 @rt_utf8_len_at(ptr %p, i64 %pos)
  %is1 = icmp eq i64 %len, 1
  br i1 %is1, label %one, label %multi
one:
  ret i64 %u0
multi:
  %p1 = add i64 %pos, 1
  %g1 = getelementptr i8, ptr %p, i64 %p1
  %b1 = load i8, ptr %g1
  %u1 = zext i8 %b1 to i64
  %m1 = and i64 %u1, 63
  %is2 = icmp eq i64 %len, 2
  br i1 %is2, label %two, label %c3
two:
  %h2 = and i64 %u0, 31
  %r2a = shl i64 %h2, 6
  %r2 = or i64 %r2a, %m1
  ret i64 %r2
c3:
  %p2 = add i64 %pos, 2
  %g2 = getelementptr i8, ptr %p, i64 %p2
  %b2 = load i8, ptr %g2
  %u2 = zext i8 %b2 to i64
  %m2 = and i64 %u2, 63
  %is3 = icmp eq i64 %len, 3
  br i1 %is3, label %three, label %four
three:
  %h3 = and i64 %u0, 15
  %s3a = shl i64 %h3, 12
  %t3 = shl i64 %m1, 6
  %r3a = or i64 %s3a, %t3
  %r3 = or i64 %r3a, %m2
  ret i64 %r3
four:
  %p3 = add i64 %pos, 3
  %g3 = getelementptr i8, ptr %p, i64 %p3
  %b3 = load i8, ptr %g3
  %u3 = zext i8 %b3 to i64
  %m3 = and i64 %u3, 63
  %h4 = and i64 %u0, 7
  %s4a = shl i64 %h4, 18
  %t4a = shl i64 %m1, 12
  %r4a = or i64 %s4a, %t4a
  %t4b = shl i64 %m2, 6
  %r4b = or i64 %r4a, %t4b
  %r4 = or i64 %r4b, %m3
  ret i64 %r4
}
define i64 @rt_utf8_encode(ptr %buf, i64 %pos, i64 %cp) {
entry:
  %is1 = icmp ult i64 %cp, 128
  br i1 %is1, label %e1, label %c2
e1:
  %g1 = getelementptr i8, ptr %buf, i64 %pos
  %b1 = trunc i64 %cp to i8
  store i8 %b1, ptr %g1
  %np1 = add i64 %pos, 1
  ret i64 %np1
c2:
  %is2 = icmp ult i64 %cp, 2048
  br i1 %is2, label %e2, label %c3
e2:
  %a2 = lshr i64 %cp, 6
  %b2a = or i64 %a2, 192
  %g2a = getelementptr i8, ptr %buf, i64 %pos
  %bb2a = trunc i64 %b2a to i8
  store i8 %bb2a, ptr %g2a
  %m2 = and i64 %cp, 63
  %b2b = or i64 %m2, 128
  %np2 = add i64 %pos, 1
  %g2b = getelementptr i8, ptr %buf, i64 %np2
  %bb2b = trunc i64 %b2b to i8
  store i8 %bb2b, ptr %g2b
  %nr2 = add i64 %pos, 2
  ret i64 %nr2
c3:
  %is3 = icmp ult i64 %cp, 65536
  br i1 %is3, label %e3, label %e4
e3:
  %a3 = lshr i64 %cp, 12
  %b3a = or i64 %a3, 224
  %g3a = getelementptr i8, ptr %buf, i64 %pos
  %bb3a = trunc i64 %b3a to i8
  store i8 %bb3a, ptr %g3a
  %m3a = lshr i64 %cp, 6
  %m3b = and i64 %m3a, 63
  %b3b = or i64 %m3b, 128
  %np3 = add i64 %pos, 1
  %g3b = getelementptr i8, ptr %buf, i64 %np3
  %bb3b = trunc i64 %b3b to i8
  store i8 %bb3b, ptr %g3b
  %m3c = and i64 %cp, 63
  %b3c = or i64 %m3c, 128
  %np3b = add i64 %pos, 2
  %g3c = getelementptr i8, ptr %buf, i64 %np3b
  %bb3c = trunc i64 %b3c to i8
  store i8 %bb3c, ptr %g3c
  %nr3 = add i64 %pos, 3
  ret i64 %nr3
e4:
  %a4 = lshr i64 %cp, 18
  %b4a = or i64 %a4, 240
  %g4a = getelementptr i8, ptr %buf, i64 %pos
  %bb4a = trunc i64 %b4a to i8
  store i8 %bb4a, ptr %g4a
  %m4a = lshr i64 %cp, 12
  %m4b = and i64 %m4a, 63
  %b4b = or i64 %m4b, 128
  %np4 = add i64 %pos, 1
  %g4b = getelementptr i8, ptr %buf, i64 %np4
  %bb4b = trunc i64 %b4b to i8
  store i8 %bb4b, ptr %g4b
  %m4c = lshr i64 %cp, 6
  %m4d = and i64 %m4c, 63
  %b4c = or i64 %m4d, 128
  %np4b = add i64 %pos, 2
  %g4c = getelementptr i8, ptr %buf, i64 %np4b
  %bb4c = trunc i64 %b4c to i8
  store i8 %bb4c, ptr %g4c
  %m4e = and i64 %cp, 63
  %b4d = or i64 %m4e, 128
  %np4c = add i64 %pos, 3
  %g4d = getelementptr i8, ptr %buf, i64 %np4c
  %bb4d = trunc i64 %b4d to i8
  store i8 %bb4d, ptr %g4d
  %nr4 = add i64 %pos, 4
  ret i64 %nr4
}
define i64 @rt_str_length(i64 %s) {
entry:
  %p = call ptr @rt_str_data(i64 %s)
  %len = call i64 @strlen(ptr %p)
  br label %loop
loop:
  %pos = phi i64 [ 0, %entry ], [ %npos, %body ]
  %units = phi i64 [ 0, %entry ], [ %nunits, %body ]
  %done = icmp sge i64 %pos, %len
  br i1 %done, label %exit, label %body
body:
  %cp = call i64 @rt_utf8_cp_at(ptr %p, i64 %pos)
  %bl = call i64 @rt_utf8_len_at(ptr %p, i64 %pos)
  %npos = add i64 %pos, %bl
  %astral = icmp ugt i64 %cp, 65535
  %add = select i1 %astral, i64 2, i64 1
  %nunits = add i64 %units, %add
  br label %loop
exit:
  %r = call i64 @rt_tag_int(i64 %units)
  ret i64 %r
}
define i64 @rt_str_char_at(i64 %s, i64 %indexw) {
entry:
  %p = call ptr @rt_str_data(i64 %s)
  %len = call i64 @strlen(ptr %p)
  %idx = call i64 @rt_unbox(i64 %indexw)
  %neg = icmp slt i64 %idx, 0
  br i1 %neg, label %oob, label %loop
loop:
  %pos = phi i64 [ 0, %entry ], [ %npos, %next ]
  %unit = phi i64 [ 0, %entry ], [ %nunit, %next ]
  %end = icmp sge i64 %pos, %len
  br i1 %end, label %oob, label %body
body:
  %cp = call i64 @rt_utf8_cp_at(ptr %p, i64 %pos)
  %bl = call i64 @rt_utf8_len_at(ptr %p, i64 %pos)
  %npos = add i64 %pos, %bl
  %here = icmp eq i64 %unit, %idx
  br i1 %here, label %found, label %next
found:
  %src = getelementptr i8, ptr %p, i64 %pos
  %r = call i64 @rt_str_from_buf(ptr %src, i64 %bl)
  ret i64 %r
next:
  %astral = icmp ugt i64 %cp, 65535
  %add = select i1 %astral, i64 2, i64 1
  %nunit = add i64 %unit, %add
  br label %loop
oob:
  %e = call i64 @rt_empty_word()
  ret i64 %e
}
define i64 @rt_upper_cp(i64 %cp) {
entry:
  %isaz = icmp uge i64 %cp, 97
  %leaz = icmp ule i64 %cp, 122
  %a = and i1 %isaz, %leaz
  br i1 %a, label %sub32a, label %c2
sub32a:
  %r = sub i64 %cp, 32
  ret i64 %r
c2:
  %is2 = icmp uge i64 %cp, 224
  %le2 = icmp ule i64 %cp, 230
  %b = and i1 %is2, %le2
  br i1 %b, label %sub32b, label %c3
sub32b:
  %r2 = sub i64 %cp, 32
  ret i64 %r2
c3:
  %is3 = icmp uge i64 %cp, 248
  %le3 = icmp ule i64 %cp, 254
  %c = and i1 %is3, %le3
  br i1 %c, label %sub32c, label %c4
sub32c:
  %r3 = sub i64 %cp, 32
  ret i64 %r3
c4:
  %is4 = icmp eq i64 %cp, 962
  br i1 %is4, label %sigma, label %c5
sigma:
  ret i64 931
c5:
  %is5a = icmp uge i64 %cp, 945
  %le5a = icmp ule i64 %cp, 961
  %d1 = and i1 %is5a, %le5a
  %is5b = icmp uge i64 %cp, 963
  %le5b = icmp ule i64 %cp, 971
  %d2 = and i1 %is5b, %le5b
  %d = or i1 %d1, %d2
  br i1 %d, label %sub32d, label %c6
sub32d:
  %r4 = sub i64 %cp, 32
  ret i64 %r4
c6:
  %is6a = icmp uge i64 %cp, 1072
  %le6a = icmp ule i64 %cp, 1087
  %e1 = and i1 %is6a, %le6a
  br i1 %e1, label %sub32e, label %c7
sub32e:
  %r5 = sub i64 %cp, 32
  ret i64 %r5
c7:
  %is7 = icmp eq i64 %cp, 1105
  br i1 %is7, label %yo, label %keep
yo:
  ret i64 1025
keep:
  ret i64 %cp
}
define i64 @rt_str_upper(i64 %s) {
entry:
  %p = call ptr @rt_str_data(i64 %s)
  %len = call i64 @strlen(ptr %p)
  %cap = mul i64 %len, 4
  %capsz = add i64 %cap, 8
  %buf = call ptr @malloc(i64 %capsz)
  br label %loop
loop:
  %pos = phi i64 [ 0, %entry ], [ %npos, %cont ]
  %out = phi i64 [ 0, %entry ], [ %nout, %cont ]
  %done = icmp sge i64 %pos, %len
  br i1 %done, label %exit, label %body
body:
  %cp = call i64 @rt_utf8_cp_at(ptr %p, i64 %pos)
  %bl = call i64 @rt_utf8_len_at(ptr %p, i64 %pos)
  %npos = add i64 %pos, %bl
  %isss = icmp eq i64 %cp, 223
  br i1 %isss, label %sharp, label %reg
sharp:
  %gs1 = getelementptr i8, ptr %buf, i64 %out
  store i8 83, ptr %gs1
  %o1 = add i64 %out, 1
  %gs2 = getelementptr i8, ptr %buf, i64 %o1
  store i8 83, ptr %gs2
  %nout0 = add i64 %out, 2
  br label %cont
reg:
  %up = call i64 @rt_upper_cp(i64 %cp)
  %nout1 = call i64 @rt_utf8_encode(ptr %buf, i64 %out, i64 %up)
  br label %cont
cont:
  %nout = phi i64 [ %nout0, %sharp ], [ %nout1, %reg ]
  br label %loop
exit:
  %r = call i64 @rt_str_from_buf(ptr %buf, i64 %out)
  ret i64 %r
}
define i64 @rt_int_to_str(i64 %w) {
entry:
  %n = call i64 @rt_unbox(i64 %w)
  %buf = call ptr @malloc(i64 40)
  store i64 1, ptr %buf
  %d = getelementptr i8, ptr %buf, i64 8
  %r = call i32 (ptr, ...) @snprintf(ptr %d, i64 32, ptr @.fmt_int, i64 %n)
  %i = ptrtoint ptr %buf to i64
  %o = or i64 %i, 1
  ret i64 %o
}
define i64 @rt_bool_to_str(i64 %w) {
entry:
  %t = icmp eq i64 %w, 5
  br i1 %t, label %tt, label %ff
tt:
  %i1 = ptrtoint ptr @.str_true to i64
  %r1 = or i64 %i1, 1
  ret i64 %r1
ff:
  %i2 = ptrtoint ptr @.str_false to i64
  %r2 = or i64 %i2, 1
  ret i64 %r2
}
define i64 @rt_null_to_str() {
entry:
  %i = ptrtoint ptr @.str_null to i64
  %r = or i64 %i, 1
  ret i64 %r
}
define i64 @rt_rat_to_str(i64 %w) {
entry:
  %isint = call i1 @rt_is_int_tag(i64 %w)
  br i1 %isint, label %asint, label %asrat
asint:
  %r = call i64 @rt_int_to_str(i64 %w)
  ret i64 %r
asrat:
  %n = call i64 @rt_load_word(i64 %w, i64 1)
  %d = call i64 @rt_load_word(i64 %w, i64 2)
  %buf = call ptr @malloc(i64 56)
  store i64 1, ptr %buf
  %dp = getelementptr i8, ptr %buf, i64 8
  %r2 = call i32 (ptr, ...) @snprintf(ptr %dp, i64 48, ptr @.fmt_rat, i64 %n, i64 %d)
  %i = ptrtoint ptr %buf to i64
  %o = or i64 %i, 1
  ret i64 %o
}
define i64 @rt_to_str(i64 %w) {
entry:
  %isint = call i1 @rt_is_int_tag(i64 %w)
  br i1 %isint, label %asint, label %c1
asint:
  %r = call i64 @rt_int_to_str(i64 %w)
  ret i64 %r
c1:
  %ist = icmp eq i64 %w, 5
  br i1 %ist, label %atrue, label %c2
atrue:
  %rt1 = call i64 @rt_bool_to_str(i64 %w)
  ret i64 %rt1
c2:
  %isf = icmp eq i64 %w, 4
  br i1 %isf, label %afalse, label %c3
afalse:
  %rf1 = call i64 @rt_bool_to_str(i64 %w)
  ret i64 %rf1
c3:
  %isn = icmp eq i64 %w, 6
  br i1 %isn, label %anull, label %c4
anull:
  %rn1 = call i64 @rt_null_to_str()
  ret i64 %rn1
c4:
  %isstr = call i1 @rt_is_str_tag(i64 %w)
  br i1 %isstr, label %asstr, label %c5
asstr:
  ret i64 %w
c5:
  %isheap = call i1 @rt_is_heap_tag(i64 %w)
  br i1 %isheap, label %asheap, label %obj
asheap:
  %k = call i64 @rt_kind(i64 %w)
  %israt = icmp eq i64 %k, 3000001
  br i1 %israt, label %asrat, label %ct
asrat:
  %rr1 = call i64 @rt_rat_to_str(i64 %w)
  ret i64 %rr1
ct:
  %ge = icmp sge i64 %k, 2000000
  %lt = icmp slt i64 %k, 3000000
  %istup = and i1 %ge, %lt
  br i1 %istup, label %tuple, label %obj
tuple:
  %arity = sub i64 %k, 2000000
  %acc0 = call i64 @rt_empty_word()
  br label %tloop
tloop:
  %i = phi i64 [ 0, %tuple ], [ %inext, %tmerge ]
  %acc = phi i64 [ %acc0, %tuple ], [ %accfin, %tmerge ]
  %done = icmp sge i64 %i, %arity
  br i1 %done, label %texit, label %tbody
tbody:
  %slot = add i64 %i, 1
  %elem = call i64 @rt_load_word(i64 %w, i64 %slot)
  %isnull = icmp eq i64 %elem, 6
  br i1 %isnull, label %el0, label %el1
el0:
  %es0 = call i64 @rt_empty_word()
  br label %eljoin
el1:
  %es1 = call i64 @rt_to_str(i64 %elem)
  br label %eljoin
eljoin:
  %es = phi i64 [ %es0, %el0 ], [ %es1, %el1 ]
  %sep = icmp sgt i64 %i, 0
  br i1 %sep, label %withsep, label %nosep
withsep:
  %ci = ptrtoint ptr @.str_comma to i64
  %cw = or i64 %ci, 1
  %accsep = call i64 @rt_str_concat(i64 %acc, i64 %cw)
  br label %tmerge
nosep:
  br label %tmerge
tmerge:
  %acc1 = phi i64 [ %acc, %nosep ], [ %accsep, %withsep ]
  %accfin = call i64 @rt_str_concat(i64 %acc1, i64 %es)
  %inext = add i64 %i, 1
  br label %tloop
texit:
  ret i64 %acc
obj:
  %i3 = ptrtoint ptr @.str_obj to i64
  %r3 = or i64 %i3, 1
  ret i64 %r3
}
define void @rt_print_value(i64 %w) {
entry:
  %s = call i64 @rt_to_str(i64 %w)
  %d = call ptr @rt_str_data(i64 %s)
  %r = call i32 @puts(ptr %d)
  ret void
}

; ---------- integer arithmetic (tagged words) ----------
define i64 @rt_check_i128(i128 %x) {
entry:
  %hi = icmp sgt i128 %x, 1152921504606846975
  %lo = icmp slt i128 %x, -1152921504606846976
  %bad = or i1 %hi, %lo
  br i1 %bad, label %ovf, label %ok
ovf:
  call void @rt_overflow()
  unreachable
ok:
  %r = trunc i128 %x to i64
  ret i64 %r
}
define i64 @rt_add_int(i64 %a, i64 %b) {
entry:
  %x = call i64 @rt_unbox(i64 %a)
  %y = call i64 @rt_unbox(i64 %b)
  %x128 = sext i64 %x to i128
  %y128 = sext i64 %y to i128
  %s = add i128 %x128, %y128
  %chk = call i64 @rt_check_i128(i128 %s)
  %r = shl i64 %chk, 3
  ret i64 %r
}
define i64 @rt_sub_int(i64 %a, i64 %b) {
entry:
  %x = call i64 @rt_unbox(i64 %a)
  %y = call i64 @rt_unbox(i64 %b)
  %x128 = sext i64 %x to i128
  %y128 = sext i64 %y to i128
  %s = sub i128 %x128, %y128
  %chk = call i64 @rt_check_i128(i128 %s)
  %r = shl i64 %chk, 3
  ret i64 %r
}
define i64 @rt_mul_int(i64 %a, i64 %b) {
entry:
  %x = call i64 @rt_unbox(i64 %a)
  %y = call i64 @rt_unbox(i64 %b)
  %x128 = sext i64 %x to i128
  %y128 = sext i64 %y to i128
  %s = mul i128 %x128, %y128
  %chk = call i64 @rt_check_i128(i128 %s)
  %r = shl i64 %chk, 3
  ret i64 %r
}
define i64 @rt_div_int(i64 %a, i64 %b) {
entry:
  %x = call i64 @rt_unbox(i64 %a)
  %y = call i64 @rt_unbox(i64 %b)
  %z = icmp eq i64 %y, 0
  br i1 %z, label %zero, label %body
zero:
  call void @rt_div_zero()
  unreachable
body:
  %x128 = sext i64 %x to i128
  %y128 = sext i64 %y to i128
  %s = sdiv i128 %x128, %y128
  %chk = call i64 @rt_check_i128(i128 %s)
  %r = shl i64 %chk, 3
  ret i64 %r
}
define i64 @rt_mod_int(i64 %a, i64 %b) {
entry:
  %x = call i64 @rt_unbox(i64 %a)
  %y = call i64 @rt_unbox(i64 %b)
  %z = icmp eq i64 %y, 0
  br i1 %z, label %zero, label %body
zero:
  call void @rt_div_zero()
  unreachable
body:
  %x128 = sext i64 %x to i128
  %y128 = sext i64 %y to i128
  %s = srem i128 %x128, %y128
  %chk = trunc i128 %s to i64
  %r = shl i64 %chk, 3
  ret i64 %r
}
define i64 @rt_abs_int(i64 %a) {
entry:
  %x = call i64 @rt_unbox(i64 %a)
  %neg = icmp slt i64 %x, 0
  br i1 %neg, label %n, label %p
n:
  %nx = sub i64 0, %x
  br label %join
p:
  br label %join
join:
  %v = phi i64 [ %nx, %n ], [ %x, %p ]
  %r = call i64 @rt_tag_int(i64 %v)
  ret i64 %r
}
define i64 @rt_mul_payload(i64 %x, i64 %y) {
entry:
  %x128 = sext i64 %x to i128
  %y128 = sext i64 %y to i128
  %s = mul i128 %x128, %y128
  %r = call i64 @rt_check_i128(i128 %s)
  ret i64 %r
}
define i64 @rt_pow_int(i64 %a, i64 %b) {
entry:
  %base = call i64 @rt_unbox(i64 %a)
  %exp = call i64 @rt_unbox(i64 %b)
  %negexp = icmp slt i64 %exp, 0
  br i1 %negexp, label %neg, label %loop
neg:
  call void @rt_overflow()
  unreachable
loop:
  %i = phi i64 [ 0, %entry ], [ %inext, %body ]
  %acc = phi i64 [ 1, %entry ], [ %acc2, %body ]
  %more = icmp slt i64 %i, %exp
  br i1 %more, label %body, label %done
body:
  %acc2 = call i64 @rt_mul_payload(i64 %acc, i64 %base)
  %inext = add i64 %i, 1
  br label %loop
done:
  %r = shl i64 %acc, 3
  ret i64 %r
}
define i64 @rt_min_int(i64 %a, i64 %b) {
entry:
  %x = call i64 @rt_unbox(i64 %a)
  %y = call i64 @rt_unbox(i64 %b)
  %c = icmp slt i64 %x, %y
  %r = select i1 %c, i64 %a, i64 %b
  ret i64 %r
}
define i64 @rt_max_int(i64 %a, i64 %b) {
entry:
  %x = call i64 @rt_unbox(i64 %a)
  %y = call i64 @rt_unbox(i64 %b)
  %c = icmp sgt i64 %x, %y
  %r = select i1 %c, i64 %a, i64 %b
  ret i64 %r
}
define i64 @rt_host_double(i64 %a) {
entry:
  %r = call i64 @rt_add_int(i64 %a, i64 %a)
  ret i64 %r
}
define i64 @rt_now_ms_raw() {
entry:
  %ts = alloca [2 x i64]
  %p = getelementptr [2 x i64], ptr %ts, i64 0, i64 0
  %c = call i32 @clock_gettime(i32 0, ptr %p)
  %sec = load i64, ptr %p
  %p1 = getelementptr [2 x i64], ptr %ts, i64 0, i64 1
  %ns = load i64, ptr %p1
  %ms1 = mul i64 %sec, 1000
  %ms2 = sdiv i64 %ns, 1000000
  %r = add i64 %ms1, %ms2
  ret i64 %r
}
define i64 @rt_now_word() {
entry:
  %ms = call i64 @rt_now_ms_raw()
  %r = call i64 @rt_tag_int(i64 %ms)
  ret i64 %r
}
define void @rt_sleep_ms(i64 %ms) {
entry:
  %neg = icmp sle i64 %ms, 0
  br i1 %neg, label %done, label %loop
loop:
  %ts = alloca [2 x i64]
  %p = getelementptr [2 x i64], ptr %ts, i64 0, i64 0
  %sec = sdiv i64 %ms, 1000
  %rem = srem i64 %ms, 1000
  %ns = mul i64 %rem, 1000000
  store i64 %sec, ptr %p
  %p1 = getelementptr [2 x i64], ptr %ts, i64 0, i64 1
  store i64 %ns, ptr %p1
  %r = call i32 @nanosleep(ptr %p, ptr null)
  %file = icmp eq i32 %r, 0
  br i1 %file, label %done, label %again
again:
  %ep = call ptr @__errno_location()
  %e = load i32, ptr %ep
  %intr = icmp eq i32 %e, 4
  br i1 %intr, label %loop, label %done
done:
  ret void
}

; ---------- rationals ----------
define i128 @rt_gcd128(i128 %a, i128 %b) {
entry:
  br label %loop
loop:
  %x = phi i128 [ %a, %entry ], [ %y, %body ]
  %y = phi i128 [ %b, %entry ], [ %r, %body ]
  %z = icmp eq i128 %y, 0
  br i1 %z, label %done, label %body
body:
  %r = srem i128 %x, %y
  br label %loop
done:
  ret i128 %x
}
define i64 @rt_rat_make128(i128 %n0, i128 %d0) {
entry:
  %dz = icmp eq i128 %d0, 0
  br i1 %dz, label %zero, label %body
zero:
  call void @rt_div_zero()
  unreachable
body:
  %dneg = icmp slt i128 %d0, 0
  br i1 %dneg, label %flip, label %keep
flip:
  %nn = sub i128 0, %n0
  %dd = sub i128 0, %d0
  br label %join
keep:
  br label %join
join:
  %n = phi i128 [ %nn, %flip ], [ %n0, %keep ]
  %d = phi i128 [ %dd, %flip ], [ %d0, %keep ]
  %aneg = icmp slt i128 %n, 0
  br i1 %aneg, label %an, label %ap
an:
  %anv = sub i128 0, %n
  br label %ajoin
ap:
  br label %ajoin
ajoin:
  %an2 = phi i128 [ %anv, %an ], [ %n, %ap ]
  %g = call i128 @rt_gcd128(i128 %an2, i128 %d)
  %gz = icmp eq i128 %g, 0
  br i1 %gz, label %g1, label %gok
g1:
  br label %gok
gok:
  %gv = phi i128 [ 1, %g1 ], [ %g, %ajoin ]
  %n1 = sdiv i128 %n, %gv
  %d1 = sdiv i128 %d, %gv
  %is1 = icmp eq i128 %d1, 1
  br i1 %is1, label %asint, label %asrat
asint:
  %chk = call i64 @rt_check_i128(i128 %n1)
  %r = shl i64 %chk, 3
  ret i64 %r
asrat:
  %nhi = icmp sgt i128 %n1, 9223372036854775807
  %nlo = icmp slt i128 %n1, -9223372036854775808
  %dhi = icmp sgt i128 %d1, 9223372036854775807
  %bad = or i1 %nhi, %nlo
  %bad2 = or i1 %bad, %dhi
  br i1 %bad2, label %ovf, label %alloc
ovf:
  call void @rt_overflow()
  unreachable
alloc:
  %o = call i64 @rt_alloc_words(i64 3)
  call void @rt_store_word(i64 %o, i64 0, i64 3000001)
  %nt = trunc i128 %n1 to i64
  %dt = trunc i128 %d1 to i64
  call void @rt_store_word(i64 %o, i64 1, i64 %nt)
  call void @rt_store_word(i64 %o, i64 2, i64 %dt)
  ret i64 %o
}
define i1 @rt_is_rat_heap(i64 %w) {
entry:
  %ish = call i1 @rt_is_heap_tag(i64 %w)
  br i1 %ish, label %chk, label %no
chk:
  %k = call i64 @rt_kind(i64 %w)
  %r = icmp eq i64 %k, 3000001
  ret i1 %r
no:
  ret i1 false
}
define i128 @rt_rat_num128(i64 %w) {
entry:
  %isint = call i1 @rt_is_int_tag(i64 %w)
  br i1 %isint, label %ai, label %ah
ai:
  %n = call i64 @rt_unbox(i64 %w)
  %r = sext i64 %n to i128
  ret i128 %r
ah:
  %v = call i64 @rt_load_word(i64 %w, i64 1)
  %r2 = sext i64 %v to i128
  ret i128 %r2
}
define i128 @rt_rat_den128(i64 %w) {
entry:
  %isint = call i1 @rt_is_int_tag(i64 %w)
  br i1 %isint, label %ai, label %ah
ai:
  ret i128 1
ah:
  %v = call i64 @rt_load_word(i64 %w, i64 2)
  %r2 = sext i64 %v to i128
  ret i128 %r2
}
define i64 @rt_rat_add(i64 %a, i64 %b) {
entry:
  %an = call i128 @rt_rat_num128(i64 %a)
  %ad = call i128 @rt_rat_den128(i64 %a)
  %bn = call i128 @rt_rat_num128(i64 %b)
  %bd = call i128 @rt_rat_den128(i64 %b)
  %t1 = mul i128 %an, %bd
  %t2 = mul i128 %bn, %ad
  %n = add i128 %t1, %t2
  %d = mul i128 %ad, %bd
  %r = call i64 @rt_rat_make128(i128 %n, i128 %d)
  ret i64 %r
}
define i64 @rt_rat_sub(i64 %a, i64 %b) {
entry:
  %an = call i128 @rt_rat_num128(i64 %a)
  %ad = call i128 @rt_rat_den128(i64 %a)
  %bn = call i128 @rt_rat_num128(i64 %b)
  %bd = call i128 @rt_rat_den128(i64 %b)
  %t1 = mul i128 %an, %bd
  %t2 = mul i128 %bn, %ad
  %n = sub i128 %t1, %t2
  %d = mul i128 %ad, %bd
  %r = call i64 @rt_rat_make128(i128 %n, i128 %d)
  ret i64 %r
}
define i64 @rt_rat_mul(i64 %a, i64 %b) {
entry:
  %an = call i128 @rt_rat_num128(i64 %a)
  %ad = call i128 @rt_rat_den128(i64 %a)
  %bn = call i128 @rt_rat_num128(i64 %b)
  %bd = call i128 @rt_rat_den128(i64 %b)
  %n = mul i128 %an, %bn
  %d = mul i128 %ad, %bd
  %r = call i64 @rt_rat_make128(i128 %n, i128 %d)
  ret i64 %r
}
define i64 @rt_rat_div(i64 %a, i64 %b) {
entry:
  %an = call i128 @rt_rat_num128(i64 %a)
  %ad = call i128 @rt_rat_den128(i64 %a)
  %bn = call i128 @rt_rat_num128(i64 %b)
  %bd = call i128 @rt_rat_den128(i64 %b)
  %n = mul i128 %an, %bd
  %d = mul i128 %ad, %bn
  %r = call i64 @rt_rat_make128(i128 %n, i128 %d)
  ret i64 %r
}
define i64 @rt_rat_make_i64(i64 %n, i64 %d) {
entry:
  %n128 = sext i64 %n to i128
  %d128 = sext i64 %d to i128
  %r = call i64 @rt_rat_make128(i128 %n128, i128 %d128)
  ret i64 %r
}
define i64 @rt_rat_from_decimal(i64 %w) {
entry:
  %p = call ptr @rt_str_data(i64 %w)
  %len = call i64 @strlen(ptr %p)
  %c0p = getelementptr i8, ptr %p, i64 0
  %c0 = load i8, ptr %c0p
  %isneg = icmp eq i8 %c0, 45
  %start = select i1 %isneg, i64 1, i64 0
  br label %intloop
intloop:
  %pos = phi i64 [ %start, %entry ], [ %ipos2, %ibody ]
  %num = phi i128 [ 0, %entry ], [ %inum2, %ibody ]
  %more = icmp slt i64 %pos, %len
  br i1 %more, label %icheck, label %afterint
icheck:
  %gp = getelementptr i8, ptr %p, i64 %pos
  %gc = load i8, ptr %gp
  %isdig = and i1 true, true
  %ge0 = icmp uge i8 %gc, 48
  %le9 = icmp ule i8 %gc, 57
  %dig = and i1 %ge0, %le9
  br i1 %dig, label %ibody, label %afterint
ibody:
  %gv = zext i8 %gc to i64
  %dv = sub i64 %gv, 48
  %dv128 = sext i64 %dv to i128
  %t1 = mul i128 %num, 10
  %inum2 = add i128 %t1, %dv128
  %ipos2 = add i64 %pos, 1
  br label %intloop
afterint:
  %pos1 = phi i64 [ %pos, %intloop ], [ %pos, %icheck ]
  %num1 = phi i128 [ %num, %intloop ], [ %num, %icheck ]
  %hasdot = icmp slt i64 %pos1, %len
  br i1 %hasdot, label %dotchk, label %finish
dotchk:
  %dp = getelementptr i8, ptr %p, i64 %pos1
  %dc = load i8, ptr %dp
  %isdot = icmp eq i8 %dc, 46
  br i1 %isdot, label %fracstart, label %finish
fracstart:
  %fpos0 = add i64 %pos1, 1
  br label %fracloop
fracloop:
  %fpos = phi i64 [ %fpos0, %fracstart ], [ %fpos2, %fbody ]
  %fnum = phi i128 [ %num1, %fracstart ], [ %fnum2, %fbody ]
  %fden = phi i128 [ 1, %fracstart ], [ %fden2, %fbody ]
  %fmore = icmp slt i64 %fpos, %len
  br i1 %fmore, label %fcheck, label %fexit
fcheck:
  %fgp = getelementptr i8, ptr %p, i64 %fpos
  %fgc = load i8, ptr %fgp
  %fge0 = icmp uge i8 %fgc, 48
  %fle9 = icmp ule i8 %fgc, 57
  %fdig = and i1 %fge0, %fle9
  br i1 %fdig, label %fbody, label %fexit
fbody:
  %fgv = zext i8 %fgc to i64
  %fdv = sub i64 %fgv, 48
  %fdv128 = sext i64 %fdv to i128
  %ft1 = mul i128 %fnum, 10
  %fnum2 = add i128 %ft1, %fdv128
  %fden2 = mul i128 %fden, 10
  %fpos2 = add i64 %fpos, 1
  br label %fracloop
fexit:
  br label %finish
finish:
  %fnumf = phi i128 [ %num1, %dotchk ], [ %num1, %afterint ], [ %fnum, %fexit ]
  %fdenf = phi i128 [ 1, %dotchk ], [ 1, %afterint ], [ %fden, %fexit ]
  %snum = select i1 %isneg, i128 0, i128 0
  br i1 %isneg, label %negn, label %posn
negn:
  %nnum = sub i128 0, %fnumf
  br label %apply
posn:
  br label %apply
apply:
  %fin = phi i128 [ %nnum, %negn ], [ %fnumf, %posn ]
  %r = call i64 @rt_rat_make128(i128 %fin, i128 %fdenf)
  ret i64 %r
}
define i64 @rt_rand_rat() {
entry:
  %old = load i64, ptr @.rand_state
  %ts = alloca [2 x i64]
  %p = getelementptr [2 x i64], ptr %ts, i64 0, i64 0
  %c = call i32 @clock_gettime(i32 1, ptr %p)
  %sec = load i64, ptr %p
  %p1 = getelementptr [2 x i64], ptr %ts, i64 0, i64 1
  %ns = load i64, ptr %p1
  %pid = call i32 @getpid()
  %pid64 = sext i32 %pid to i64
  %t = mul i64 %sec, 1000000007
  %t2 = add i64 %t, %ns
  %t3 = mul i64 %pid64, 97
  %t4 = add i64 %t2, %t3
  %m = mul i64 %old, 6364136223846793005
  %new = add i64 %m, %t4
  store i64 %new, ptr @.rand_state
  %shr = lshr i64 %new, 33
  %n = urem i64 %shr, 1000000
  %r = call i64 @rt_rat_make_i64(i64 %n, i64 1000000)
  ret i64 %r
}

; ---------- file helpers ----------
define i64 @rt_errno_str() {
entry:
  %ep = call ptr @__errno_location()
  %e = load i32, ptr %ep
  %s = call ptr @strerror(i32 %e)
  %r = call i64 @rt_str_from_cstr(ptr %s)
  ret i64 %r
}
define i64 @rt_open_read(i64 %pathw) {
entry:
  %p = call ptr @rt_str_data(i64 %pathw)
  %fd = call i64 (ptr, i32, ...) @open(ptr %p, i32 0)
  ret i64 %fd
}
define i64 @rt_open_write(i64 %pathw) {
entry:
  %p = call ptr @rt_str_data(i64 %pathw)
  %fd = call i64 (ptr, i32, ...) @open(ptr %p, i32 577, i32 420)
  ret i64 %fd
}
define i64 @rt_read_all_fd(i64 %fd) {
entry:
  %cap = alloca i64
  store i64 1024, ptr %cap
  %lenp = alloca i64
  store i64 0, ptr %lenp
  %bufp = alloca ptr
  %b0 = call ptr @malloc(i64 1024)
  store ptr %b0, ptr %bufp
  br label %loop
loop:
  %len = load i64, ptr %lenp
  %capv = load i64, ptr %cap
  %buf = load ptr, ptr %bufp
  %spare = sub i64 %capv, %len
  %need = icmp slt i64 %spare, 2
  br i1 %need, label %grow, label %rd
grow:
  %ncap = mul i64 %capv, 2
  %nb = call ptr @realloc(ptr %buf, i64 %ncap)
  store ptr %nb, ptr %bufp
  store i64 %ncap, ptr %cap
  br label %loop
rd:
  %dst = getelementptr i8, ptr %buf, i64 %len
  %want = sub i64 %capv, %len
  %n = call i64 @read(i64 %fd, ptr %dst, i64 %want)
  %eof = icmp sle i64 %n, 0
  br i1 %eof, label %exit, label %got
got:
  %nlen = add i64 %len, %n
  store i64 %nlen, ptr %lenp
  br label %loop
exit:
  %fb = load ptr, ptr %bufp
  %fl = load i64, ptr %lenp
  %r = call i64 @rt_str_from_buf(ptr %fb, i64 %fl)
  ret i64 %r
}
define i64 @rt_write_all_fd(i64 %fd, i64 %dataw) {
entry:
  %p = call ptr @rt_str_data(i64 %dataw)
  %len = call i64 @strlen(ptr %p)
  br label %loop
loop:
  %off = phi i64 [ 0, %entry ], [ %noff, %body ]
  %done = icmp sge i64 %off, %len
  br i1 %done, label %ok, label %body
body:
  %src = getelementptr i8, ptr %p, i64 %off
  %want = sub i64 %len, %off
  %n = call i64 @write(i64 %fd, ptr %src, i64 %want)
  %le0 = icmp sle i64 %n, 0
  br i1 %le0, label %fail, label %adv
adv:
  %noff = add i64 %off, %n
  br label %loop
ok:
  ret i64 1
fail:
  ret i64 0
}
define i64 @rt_read_line() {
entry:
  %in = load ptr, ptr @stdin
  %raw = call i64 @getline(ptr @.line_buf, ptr @.line_cap, ptr %in)
  %failed = icmp slt i64 %raw, 0
  br i1 %failed, label %eof, label %have
eof:
  %e = call i64 @rt_empty_word()
  ret i64 %e
have:
  %src = load ptr, ptr @.line_buf
  %len0 = call i64 @strlen(ptr %src)
  %has0 = icmp sgt i64 %len0, 0
  br i1 %has0, label %check_nl, label %copy
check_nl:
  %last0 = sub i64 %len0, 1
  %p0 = getelementptr i8, ptr %src, i64 %last0
  %c0 = load i8, ptr %p0
  %is_nl = icmp eq i8 %c0, 10
  br i1 %is_nl, label %strip_nl, label %check_cr
strip_nl:
  store i8 0, ptr %p0
  br label %check_cr
check_cr:
  %len1 = call i64 @strlen(ptr %src)
  %has1 = icmp sgt i64 %len1, 0
  br i1 %has1, label %do_cr, label %copy
do_cr:
  %last1 = sub i64 %len1, 1
  %p1 = getelementptr i8, ptr %src, i64 %last1
  %c1 = load i8, ptr %p1
  %is_cr = icmp eq i8 %c1, 13
  br i1 %is_cr, label %strip_cr, label %copy
strip_cr:
  store i8 0, ptr %p1
  br label %copy
copy:
  %len = call i64 @strlen(ptr %src)
  %r = call i64 @rt_str_from_buf(ptr %src, i64 %len)
  ret i64 %r
}

; ---------- closure application ----------
define i64 @rt_apply1(i64 %closure, i64 %arg) {
entry:
  %untag = and i64 %closure, -8
  %fpw = call i64 @rt_load_word(i64 %untag, i64 2)
  %fp = inttoptr i64 %fpw to ptr
  %r = call i64 (i64, i64) %fp(i64 %untag, i64 %arg)
  ret i64 %r
}

; ---------- JSON ----------
define void @rt_json_init(i64 %w) {
entry:
  %p = call ptr @rt_str_data(i64 %w)
  store ptr %p, ptr @.json_ptr
  %l = call i64 @strlen(ptr %p)
  store i64 %l, ptr @.json_len
  store i64 0, ptr @.json_pos
  store i64 0, ptr @.json_err
  ret void
}
define i64 @rt_json_peek() {
entry:
  %pos = load i64, ptr @.json_pos
  %len = load i64, ptr @.json_len
  %end = icmp sge i64 %pos, %len
  br i1 %end, label %eof, label %have
eof:
  ret i64 -1
have:
  %p = load ptr, ptr @.json_ptr
  %g = getelementptr i8, ptr %p, i64 %pos
  %b = load i8, ptr %g
  %u = zext i8 %b to i64
  ret i64 %u
}
define void @rt_json_skip_ws() {
entry:
  br label %loop
loop:
  %c = call i64 @rt_json_peek()
  %is_ws = or i64 %c, 0
  %sp = icmp eq i64 %c, 32
  %tab = icmp eq i64 %c, 9
  %nl = icmp eq i64 %c, 10
  %cr = icmp eq i64 %c, 13
  %t1 = or i1 %sp, %tab
  %t2 = or i1 %nl, %cr
  %ws = or i1 %t1, %t2
  br i1 %ws, label %adv, label %done
adv:
  %pos = load i64, ptr @.json_pos
  %npos = add i64 %pos, 1
  store i64 %npos, ptr @.json_pos
  br label %loop
done:
  ret void
}
define i64 @rt_json_hexval(i64 %c) {
entry:
  %isd1 = icmp uge i64 %c, 48
  %isd2 = icmp ule i64 %c, 57
  %d = and i1 %isd1, %isd2
  br i1 %d, label %dig, label %c1
dig:
  %r = sub i64 %c, 48
  ret i64 %r
c1:
  %isa1 = icmp uge i64 %c, 97
  %isa2 = icmp ule i64 %c, 102
  %a = and i1 %isa1, %isa2
  br i1 %a, label %low, label %c2
low:
  %t = sub i64 %c, 87
  ret i64 %t
c2:
  %isA1 = icmp uge i64 %c, 65
  %isA2 = icmp ule i64 %c, 70
  %A = and i1 %isA1, %isA2
  br i1 %A, label %up, label %bad
up:
  %t2 = sub i64 %c, 55
  ret i64 %t2
bad:
  ret i64 -1
}
define i64 @rt_json_hex4() {
entry:
  %pos = load i64, ptr @.json_pos
  %len = load i64, ptr @.json_len
  %need = add i64 %pos, 4
  %short = icmp sgt i64 %need, %len
  br i1 %short, label %bad, label %rd
bad:
  store i64 1, ptr @.json_err
  ret i64 -1
rd:
  %p = load ptr, ptr @.json_ptr
  %g0 = getelementptr i8, ptr %p, i64 %pos
  %b0 = load i8, ptr %g0
  %c0 = zext i8 %b0 to i64
  %h0 = call i64 @rt_json_hexval(i64 %c0)
  %p1 = add i64 %pos, 1
  %g1 = getelementptr i8, ptr %p, i64 %p1
  %b1 = load i8, ptr %g1
  %c1v = zext i8 %b1 to i64
  %h1 = call i64 @rt_json_hexval(i64 %c1v)
  %p2 = add i64 %pos, 2
  %g2 = getelementptr i8, ptr %p, i64 %p2
  %b2 = load i8, ptr %g2
  %c2v = zext i8 %b2 to i64
  %h2 = call i64 @rt_json_hexval(i64 %c2v)
  %p3 = add i64 %pos, 3
  %g3 = getelementptr i8, ptr %p, i64 %p3
  %b3 = load i8, ptr %g3
  %c3v = zext i8 %b3 to i64
  %h3 = call i64 @rt_json_hexval(i64 %c3v)
  %anybad = or i64 %h0, %h1
  %anybad2 = or i64 %anybad, %h2
  %anybad3 = or i64 %anybad2, %h3
  %neg = icmp slt i64 %anybad3, 0
  br i1 %neg, label %bad2, label %ok
bad2:
  store i64 1, ptr @.json_err
  ret i64 -1
ok:
  %n1 = shl i64 %h0, 12
  %n2a = shl i64 %h1, 8
  %n2 = or i64 %n1, %n2a
  %n3a = shl i64 %h2, 4
  %n3 = or i64 %n2, %n3a
  %n4 = or i64 %n3, %h3
  %npos = add i64 %pos, 4
  store i64 %npos, ptr @.json_pos
  ret i64 %n4
}
define i64 @rt_json_parse_string() {
entry:
  %c = call i64 @rt_json_peek()
  %isq = icmp eq i64 %c, 34
  br i1 %isq, label %open, label %bad
bad:
  store i64 1, ptr @.json_err
  %e = call i64 @rt_empty_word()
  ret i64 %e
open:
  %pos0 = load i64, ptr @.json_pos
  %npos0 = add i64 %pos0, 1
  store i64 %npos0, ptr @.json_pos
  %len = load i64, ptr @.json_len
  %cap = add i64 %len, 1
  %buf = call ptr @malloc(i64 %cap)
  %outp = alloca i64
  store i64 0, ptr %outp
  br label %loop
loop:
  %err = load i64, ptr @.json_err
  %haserr = icmp ne i64 %err, 0
  br i1 %haserr, label %fail, label %rd
fail:
  %e2 = call i64 @rt_empty_word()
  ret i64 %e2
rd:
  %ch = call i64 @rt_json_peek()
  %eof = icmp slt i64 %ch, 0
  br i1 %eof, label %bad2, label %c1
bad2:
  store i64 1, ptr @.json_err
  br label %loop
c1:
  %isq2 = icmp eq i64 %ch, 34
  br i1 %isq2, label %close, label %c2
close:
  %posc = load i64, ptr @.json_pos
  %nposc = add i64 %posc, 1
  store i64 %nposc, ptr @.json_pos
  %outc = load i64, ptr %outp
  %r = call i64 @rt_str_from_buf(ptr %buf, i64 %outc)
  ret i64 %r
c2:
  %isbs = icmp eq i64 %ch, 92
  br i1 %isbs, label %esc, label %plain
plain:
  %out = load i64, ptr %outp
  %dst = getelementptr i8, ptr %buf, i64 %out
  %bb = trunc i64 %ch to i8
  store i8 %bb, ptr %dst
  %nout = add i64 %out, 1
  store i64 %nout, ptr %outp
  %pos3 = load i64, ptr @.json_pos
  %npos3 = add i64 %pos3, 1
  store i64 %npos3, ptr @.json_pos
  br label %loop
esc:
  %pos4 = load i64, ptr @.json_pos
  %epos = add i64 %pos4, 1
  store i64 %epos, ptr @.json_pos
  %ec = call i64 @rt_json_peek()
  %eok = icmp sge i64 %ec, 0
  br i1 %eok, label %e1, label %bad3
bad3:
  store i64 1, ptr @.json_err
  br label %loop
e1:
  %pos5 = load i64, ptr @.json_pos
  %npos5 = add i64 %pos5, 1
  store i64 %npos5, ptr @.json_pos
  %isq3 = icmp eq i64 %ec, 34
  br i1 %isq3, label %putq, label %e2b
putq:
  %outq = load i64, ptr %outp
  %dq = getelementptr i8, ptr %buf, i64 %outq
  store i8 34, ptr %dq
  %noutq = add i64 %outq, 1
  store i64 %noutq, ptr %outp
  br label %loop
e2b:
  %isbs2 = icmp eq i64 %ec, 92
  br i1 %isbs2, label %putbs, label %e3
putbs:
  %outb = load i64, ptr %outp
  %db = getelementptr i8, ptr %buf, i64 %outb
  store i8 92, ptr %db
  %noutb = add i64 %outb, 1
  store i64 %noutb, ptr %outp
  br label %loop
e3:
  %issl = icmp eq i64 %ec, 47
  br i1 %issl, label %putsl, label %e4
putsl:
  %outs = load i64, ptr %outp
  %ds = getelementptr i8, ptr %buf, i64 %outs
  store i8 47, ptr %ds
  %nouts = add i64 %outs, 1
  store i64 %nouts, ptr %outp
  br label %loop
e4:
  %isb = icmp eq i64 %ec, 98
  br i1 %isb, label %put8, label %e5
put8:
  %out8 = load i64, ptr %outp
  %d8 = getelementptr i8, ptr %buf, i64 %out8
  store i8 8, ptr %d8
  %nout8 = add i64 %out8, 1
  store i64 %nout8, ptr %outp
  br label %loop
e5:
  %isf = icmp eq i64 %ec, 102
  br i1 %isf, label %put12, label %e6
put12:
  %out12 = load i64, ptr %outp
  %d12 = getelementptr i8, ptr %buf, i64 %out12
  store i8 12, ptr %d12
  %nout12 = add i64 %out12, 1
  store i64 %nout12, ptr %outp
  br label %loop
e6:
  %isn2 = icmp eq i64 %ec, 110
  br i1 %isn2, label %put10, label %e7
put10:
  %out10 = load i64, ptr %outp
  %d10 = getelementptr i8, ptr %buf, i64 %out10
  store i8 10, ptr %d10
  %nout10 = add i64 %out10, 1
  store i64 %nout10, ptr %outp
  br label %loop
e7:
  %isr = icmp eq i64 %ec, 114
  br i1 %isr, label %put13, label %e8
put13:
  %out13 = load i64, ptr %outp
  %d13 = getelementptr i8, ptr %buf, i64 %out13
  store i8 13, ptr %d13
  %nout13 = add i64 %out13, 1
  store i64 %nout13, ptr %outp
  br label %loop
e8:
  %ist = icmp eq i64 %ec, 116
  br i1 %ist, label %put9, label %e9
put9:
  %out9 = load i64, ptr %outp
  %d9 = getelementptr i8, ptr %buf, i64 %out9
  store i8 9, ptr %d9
  %nout9 = add i64 %out9, 1
  store i64 %nout9, ptr %outp
  br label %loop
e9:
  %isu = icmp eq i64 %ec, 117
  br i1 %isu, label %uni, label %bad4
bad4:
  store i64 1, ptr @.json_err
  br label %loop
uni:
  %cp = call i64 @rt_json_hex4()
  %cperr = icmp slt i64 %cp, 0
  br i1 %cperr, label %loop, label %cpchk
cpchk:
  %ishi = icmp uge i64 %cp, 55296
  %lehi = icmp ule i64 %cp, 56319
  %hi = and i1 %ishi, %lehi
  br i1 %hi, label %surro, label %emitcp
surro:
  %pchk1 = call i64 @rt_json_peek()
  %bs1 = icmp eq i64 %pchk1, 92
  br i1 %bs1, label %surro2, label %emitcp
surro2:
  %posu = load i64, ptr @.json_pos
  %pu1 = add i64 %posu, 1
  %pp = load ptr, ptr @.json_ptr
  %g1u = getelementptr i8, ptr %pp, i64 %pu1
  %b1u = load i8, ptr %g1u
  %isuu = icmp eq i8 %b1u, 117
  br i1 %isuu, label %surro3, label %emitcp
surro3:
  %nposu = add i64 %posu, 2
  store i64 %nposu, ptr @.json_pos
  %lo = call i64 @rt_json_hex4()
  %loerr = icmp slt i64 %lo, 0
  br i1 %loerr, label %loop, label %locheck
locheck:
  %islo1 = icmp uge i64 %lo, 56320
  %islo2 = icmp ule i64 %lo, 57343
  %islo = and i1 %islo1, %islo2
  br i1 %islo, label %combine, label %emitcp2
combine:
  %hiadj = sub i64 %cp, 55296
  %loadj = sub i64 %lo, 56320
  %t1u = shl i64 %hiadj, 10
  %t2u = add i64 %t1u, %loadj
  %full = add i64 %t2u, 65536
  br label %emitfull
emitcp2:
  br label %emitcombo
emitfull:
  %outf = load i64, ptr %outp
  %noutf = call i64 @rt_utf8_encode(ptr %buf, i64 %outf, i64 %full)
  store i64 %noutf, ptr %outp
  br label %loop
emitcombo:
  %outc2 = load i64, ptr %outp
  %noutc2 = call i64 @rt_utf8_encode(ptr %buf, i64 %outc2, i64 %cp)
  store i64 %noutc2, ptr %outp
  br label %loop
emitcp:
  %outcp = load i64, ptr %outp
  %noutcp = call i64 @rt_utf8_encode(ptr %buf, i64 %outcp, i64 %cp)
  store i64 %noutcp, ptr %outp
  br label %loop
}
define i64 @rt_json_escape(i64 %w) {
entry:
  %p = call ptr @rt_str_data(i64 %w)
  %len = call i64 @strlen(ptr %p)
  %cap1 = mul i64 %len, 6
  %cap = add i64 %cap1, 3
  %buf = call ptr @malloc(i64 %cap)
  %outp = alloca i64
  %ipos = alloca i64
  store i64 0, ptr %ipos
  %g0 = getelementptr i8, ptr %buf, i64 0
  store i8 34, ptr %g0
  store i64 1, ptr %outp
  br label %loop
loop:
  %v = load i64, ptr %ipos
  %done = icmp sge i64 %v, %len
  br i1 %done, label %exit, label %step
step:
  %i = load i64, ptr %ipos
  %np = add i64 %i, 1
  store i64 %np, ptr %ipos
  %g = getelementptr i8, ptr %p, i64 %i
  %b = load i8, ptr %g
  %u = zext i8 %b to i64
  %out = load i64, ptr %outp
  %isq = icmp eq i64 %u, 34
  br i1 %isq, label %two, label %c1
two:
  %d1 = getelementptr i8, ptr %buf, i64 %out
  store i8 92, ptr %d1
  %o1 = add i64 %out, 1
  %d2 = getelementptr i8, ptr %buf, i64 %o1
  store i8 34, ptr %d2
  %no1 = add i64 %out, 2
  store i64 %no1, ptr %outp
  br label %loop
c1:
  %isbs = icmp eq i64 %u, 92
  br i1 %isbs, label %twobs, label %c2
twobs:
  %e1 = getelementptr i8, ptr %buf, i64 %out
  store i8 92, ptr %e1
  %o2 = add i64 %out, 1
  %e2 = getelementptr i8, ptr %buf, i64 %o2
  store i8 92, ptr %e2
  %no2 = add i64 %out, 2
  store i64 %no2, ptr %outp
  br label %loop
c2:
  %is8 = icmp eq i64 %u, 8
  br i1 %is8, label %tb, label %c3
tb:
  %f1 = getelementptr i8, ptr %buf, i64 %out
  store i8 92, ptr %f1
  %o3 = add i64 %out, 1
  %f2 = getelementptr i8, ptr %buf, i64 %o3
  store i8 98, ptr %f2
  %no3 = add i64 %out, 2
  store i64 %no3, ptr %outp
  br label %loop
c3:
  %is9 = icmp eq i64 %u, 9
  br i1 %is9, label %tt, label %c4
tt:
  %g1 = getelementptr i8, ptr %buf, i64 %out
  store i8 92, ptr %g1
  %o4 = add i64 %out, 1
  %g2 = getelementptr i8, ptr %buf, i64 %o4
  store i8 116, ptr %g2
  %no4 = add i64 %out, 2
  store i64 %no4, ptr %outp
  br label %loop
c4:
  %is10 = icmp eq i64 %u, 10
  br i1 %is10, label %tn, label %c5
tn:
  %h1 = getelementptr i8, ptr %buf, i64 %out
  store i8 92, ptr %h1
  %o5 = add i64 %out, 1
  %h2 = getelementptr i8, ptr %buf, i64 %o5
  store i8 110, ptr %h2
  %no5 = add i64 %out, 2
  store i64 %no5, ptr %outp
  br label %loop
c5:
  %is12 = icmp eq i64 %u, 12
  br i1 %is12, label %tf, label %c6
tf:
  %j1 = getelementptr i8, ptr %buf, i64 %out
  store i8 92, ptr %j1
  %o6 = add i64 %out, 1
  %j2 = getelementptr i8, ptr %buf, i64 %o6
  store i8 102, ptr %j2
  %no6 = add i64 %out, 2
  store i64 %no6, ptr %outp
  br label %loop
c6:
  %is13 = icmp eq i64 %u, 13
  br i1 %is13, label %tr, label %c7
tr:
  %k1 = getelementptr i8, ptr %buf, i64 %out
  store i8 92, ptr %k1
  %o7 = add i64 %out, 1
  %k2 = getelementptr i8, ptr %buf, i64 %o7
  store i8 114, ptr %k2
  %no7 = add i64 %out, 2
  store i64 %no7, ptr %outp
  br label %loop
c7:
  %lt32 = icmp ult i64 %u, 32
  br i1 %lt32, label %uni, label %plain
uni:
  %u1p = getelementptr i8, ptr %buf, i64 %out
  store i8 92, ptr %u1p
  %uo1 = add i64 %out, 1
  %u1 = getelementptr i8, ptr %buf, i64 %uo1
  store i8 117, ptr %u1
  %uo2 = add i64 %out, 2
  %u2 = getelementptr i8, ptr %buf, i64 %uo2
  store i8 48, ptr %u2
  %uo3 = add i64 %out, 3
  %u3 = getelementptr i8, ptr %buf, i64 %uo3
  store i8 48, ptr %u3
  %hib = lshr i64 %u, 4
  %uo4 = add i64 %out, 4
  %u4p = getelementptr i8, ptr %buf, i64 %uo4
  %hg = getelementptr i8, ptr @.hexdg, i64 %hib
  %hv = load i8, ptr %hg
  store i8 %hv, ptr %u4p
  %lob = and i64 %u, 15
  %uo5 = add i64 %out, 5
  %u5p = getelementptr i8, ptr %buf, i64 %uo5
  %lg = getelementptr i8, ptr @.hexdg, i64 %lob
  %lv = load i8, ptr %lg
  store i8 %lv, ptr %u5p
  %nou = add i64 %out, 6
  store i64 %nou, ptr %outp
  br label %loop
plain:
  %pd = getelementptr i8, ptr %buf, i64 %out
  %pb = trunc i64 %u to i8
  store i8 %pb, ptr %pd
  %nop = add i64 %out, 1
  store i64 %nop, ptr %outp
  br label %loop
exit:
  %outf = load i64, ptr %outp
  %ce = getelementptr i8, ptr %buf, i64 %outf
  store i8 34, ptr %ce
  %fin = add i64 %outf, 1
  %r = call i64 @rt_str_from_buf(ptr %buf, i64 %fin)
  ret i64 %r
}
define i64 @rt_json_number_str() {
entry:
  %start = load i64, ptr @.json_pos
  br label %scan
scan:
  %c = call i64 @rt_json_peek()
  %isdig1 = icmp uge i64 %c, 48
  %isdig2 = icmp ule i64 %c, 57
  %d1 = and i1 %isdig1, %isdig2
  %isdot = icmp eq i64 %c, 46
  %ise = icmp eq i64 %c, 101
  %isE = icmp eq i64 %c, 69
  %isplus = icmp eq i64 %c, 43
  %isminus = icmp eq i64 %c, 45
  %t1 = or i1 %d1, %isdot
  %t2 = or i1 %ise, %isE
  %t3 = or i1 %t1, %t2
  %t4 = or i1 %t3, %isplus
  %all = or i1 %t4, %isminus
  br i1 %all, label %adv, label %done
adv:
  %pos = load i64, ptr @.json_pos
  %npos = add i64 %pos, 1
  store i64 %npos, ptr @.json_pos
  br label %scan
done:
  %endp = load i64, ptr @.json_pos
  %tl = sub i64 %endp, %start
  %is0 = icmp sle i64 %tl, 0
  br i1 %is0, label %bad, label %copy
bad:
  store i64 1, ptr @.json_err
  %eb = call i64 @rt_empty_word()
  ret i64 %eb
copy:
  %p = load ptr, ptr @.json_ptr
  %src = getelementptr i8, ptr %p, i64 %start
  %r = call i64 @rt_str_from_buf(ptr %src, i64 %tl)
  ret i64 %r
}
define i64 @rt_str_eq(i64 %a, i64 %b) {
entry:
  %ia = call i1 @rt_is_str_tag(i64 %a)
  %ib = call i1 @rt_is_str_tag(i64 %b)
  %both = and i1 %ia, %ib
  br i1 %both, label %cmp, label %ptr
cmp:
  %c = call i32 @rt_str_cmp(i64 %a, i64 %b)
  %z = icmp eq i32 %c, 0
  %r1 = select i1 %z, i64 5, i64 4
  ret i64 %r1
ptr:
  %eq = icmp eq i64 %a, %b
  %r2 = select i1 %eq, i64 5, i64 4
  ret i64 %r2
}
define i64 @rt_lit(ptr %g) {
entry:
  %i = ptrtoint ptr %g to i64
  %r = or i64 %i, 1
  ret i64 %r
}
define i64 @rt_json_node(i64 %text, i64 %isstr) {
entry:
  %o = call i64 @rt_alloc_words(i64 3)
  call void @rt_store_word(i64 %o, i64 0, i64 4000001)
  call void @rt_store_word(i64 %o, i64 1, i64 %text)
  call void @rt_store_word(i64 %o, i64 2, i64 %isstr)
  ret i64 %o
}
define i64 @rt_json_node_text(i64 %n) {
entry:
  %r = call i64 @rt_load_word(i64 %n, i64 1)
  ret i64 %r
}
define i64 @rt_json_node_isstr(i64 %n) {
entry:
  %r = call i64 @rt_load_word(i64 %n, i64 2)
  ret i64 %r
}
define i64 @rt_json_elem_text(i64 %n) {
entry:
  %t = call i64 @rt_json_node_text(i64 %n)
  %f = call i64 @rt_json_node_isstr(i64 %n)
  %iss = icmp eq i64 %f, 5
  br i1 %iss, label %quote, label %raw
quote:
  %q = call i64 @rt_json_escape(i64 %t)
  ret i64 %q
raw:
  ret i64 %t
}
define i64 @rt_json_parse_norm() {
entry:
  call void @rt_json_skip_ws()
  %c = call i64 @rt_json_peek()
  %isq = icmp eq i64 %c, 34
  br i1 %isq, label %pstr, label %c1
pstr:
  %sv = call i64 @rt_json_parse_string()
  %sn = call i64 @rt_json_node(i64 %sv, i64 5)
  ret i64 %sn
c1:
  %isdig1 = icmp uge i64 %c, 48
  %isdig2 = icmp ule i64 %c, 57
  %isdig = and i1 %isdig1, %isdig2
  %isneg = icmp eq i64 %c, 45
  %isnum = or i1 %isdig, %isneg
  br i1 %isnum, label %pnum, label %c2
pnum:
  %nv = call i64 @rt_json_number_str()
  %nn = call i64 @rt_json_node(i64 %nv, i64 4)
  ret i64 %nn
c2:
  %ist = icmp eq i64 %c, 116
  br i1 %ist, label %ptrue, label %c3
ptrue:
  %pos1 = load i64, ptr @.json_pos
  %np1 = add i64 %pos1, 4
  store i64 %np1, ptr @.json_pos
  %tv = call i64 @rt_lit(ptr @.lit_true)
  %tn = call i64 @rt_json_node(i64 %tv, i64 4)
  ret i64 %tn
c3:
  %isf = icmp eq i64 %c, 102
  br i1 %isf, label %pfalse, label %c4
pfalse:
  %pos2 = load i64, ptr @.json_pos
  %np2 = add i64 %pos2, 5
  store i64 %np2, ptr @.json_pos
  %fv = call i64 @rt_lit(ptr @.lit_false)
  %fn = call i64 @rt_json_node(i64 %fv, i64 4)
  ret i64 %fn
c4:
  %isn = icmp eq i64 %c, 110
  br i1 %isn, label %pnull, label %c5
pnull:
  %pos3 = load i64, ptr @.json_pos
  %np3 = add i64 %pos3, 4
  store i64 %np3, ptr @.json_pos
  %nv2 = call i64 @rt_lit(ptr @.lit_null)
  %nn2 = call i64 @rt_json_node(i64 %nv2, i64 4)
  ret i64 %nn2
c5:
  %isarr = icmp eq i64 %c, 91
  br i1 %isarr, label %parr, label %c6
parr:
  %posa = load i64, ptr @.json_pos
  %npa = add i64 %posa, 1
  store i64 %npa, ptr @.json_pos
  call void @rt_json_skip_ws()
  %ca = call i64 @rt_json_peek()
  %ac = icmp eq i64 %ca, 93
  br i1 %ac, label %arr_empty, label %arr_first
arr_empty:
  %posae = load i64, ptr @.json_pos
  %npae = add i64 %posae, 1
  store i64 %npae, ptr @.json_pos
  %ev = call i64 @rt_lit(ptr @.lit_arr_open)
  %ec = call i64 @rt_lit(ptr @.lit_arr_close)
  %eall = call i64 @rt_str_concat(i64 %ev, i64 %ec)
  %en = call i64 @rt_json_node(i64 %eall, i64 4)
  ret i64 %en
arr_first:
  %op = call i64 @rt_lit(ptr @.lit_arr_open)
  %first = call i64 @rt_json_parse_norm()
  %ft = call i64 @rt_json_elem_text(i64 %first)
  %acc0 = call i64 @rt_str_concat(i64 %op, i64 %ft)
  br label %arr_loop
arr_loop:
  %acc = phi i64 [ %acc0, %arr_first ], [ %acc3, %arr_more ]
  call void @rt_json_skip_ws()
  %cn = call i64 @rt_json_peek()
  %iscomma = icmp eq i64 %cn, 44
  br i1 %iscomma, label %arr_more, label %arr_end
arr_more:
  %posm = load i64, ptr @.json_pos
  %npm = add i64 %posm, 1
  store i64 %npm, ptr @.json_pos
  %item = call i64 @rt_json_parse_norm()
  %it = call i64 @rt_json_elem_text(i64 %item)
  %cm = call i64 @rt_lit(ptr @.lit_comma)
  %acc1 = call i64 @rt_str_concat(i64 %acc, i64 %cm)
  %acc3 = call i64 @rt_str_concat(i64 %acc1, i64 %it)
  br label %arr_loop
arr_end:
  %isend = icmp eq i64 %cn, 93
  br i1 %isend, label %arr_fin, label %arr_bad
arr_fin:
  %posf = load i64, ptr @.json_pos
  %npf = add i64 %posf, 1
  store i64 %npf, ptr @.json_pos
  %cl = call i64 @rt_lit(ptr @.lit_arr_close)
  %fin = call i64 @rt_str_concat(i64 %acc, i64 %cl)
  %finn = call i64 @rt_json_node(i64 %fin, i64 4)
  ret i64 %finn
arr_bad:
  store i64 1, ptr @.json_err
  %eb2 = call i64 @rt_empty_word()
  %ebn = call i64 @rt_json_node(i64 %eb2, i64 4)
  ret i64 %ebn
c6:
  %isobj = icmp eq i64 %c, 123
  br i1 %isobj, label %pobj, label %perr
perr:
  store i64 1, ptr @.json_err
  %pe = call i64 @rt_empty_word()
  %pen = call i64 @rt_json_node(i64 %pe, i64 4)
  ret i64 %pen
pobj:
  %poso = load i64, ptr @.json_pos
  %npo = add i64 %poso, 1
  store i64 %npo, ptr @.json_pos
  call void @rt_json_skip_ws()
  %co = call i64 @rt_json_peek()
  %oc = icmp eq i64 %co, 125
  br i1 %oc, label %obj_empty, label %obj_first
obj_empty:
  %posoe = load i64, ptr @.json_pos
  %npoe = add i64 %posoe, 1
  store i64 %npoe, ptr @.json_pos
  %ov = call i64 @rt_lit(ptr @.lit_obj_open)
  %ocl = call i64 @rt_lit(ptr @.lit_obj_close)
  %oall = call i64 @rt_str_concat(i64 %ov, i64 %ocl)
  %on = call i64 @rt_json_node(i64 %oall, i64 4)
  ret i64 %on
obj_first:
  %oop = call i64 @rt_lit(ptr @.lit_obj_open)
  %k0 = call i64 @rt_json_parse_string()
  %kq0 = call i64 @rt_json_escape(i64 %k0)
  call void @rt_json_skip_ws()
  %cpos = load i64, ptr @.json_pos
  %ncpos = add i64 %cpos, 1
  store i64 %ncpos, ptr @.json_pos
  %v0 = call i64 @rt_json_parse_norm()
  %vt0 = call i64 @rt_json_elem_text(i64 %v0)
  %colon0 = call i64 @rt_lit(ptr @.lit_colon)
  %o1 = call i64 @rt_str_concat(i64 %oop, i64 %kq0)
  %o2 = call i64 @rt_str_concat(i64 %o1, i64 %colon0)
  %o3 = call i64 @rt_str_concat(i64 %o2, i64 %vt0)
  br label %obj_loop
obj_loop:
  %oacc = phi i64 [ %o3, %obj_first ], [ %oa4, %obj_more ]
  call void @rt_json_skip_ws()
  %cn2 = call i64 @rt_json_peek()
  %ocm = icmp eq i64 %cn2, 44
  br i1 %ocm, label %obj_more, label %obj_end
obj_more:
  %posom = load i64, ptr @.json_pos
  %npom = add i64 %posom, 1
  store i64 %npom, ptr @.json_pos
  call void @rt_json_skip_ws()
  %km = call i64 @rt_json_parse_string()
  %kqm = call i64 @rt_json_escape(i64 %km)
  call void @rt_json_skip_ws()
  %cpm = load i64, ptr @.json_pos
  %ncpm = add i64 %cpm, 1
  store i64 %ncpm, ptr @.json_pos
  %vm = call i64 @rt_json_parse_norm()
  %vtm = call i64 @rt_json_elem_text(i64 %vm)
  %comm = call i64 @rt_lit(ptr @.lit_comma)
  %oa1 = call i64 @rt_str_concat(i64 %oacc, i64 %comm)
  %oa2 = call i64 @rt_str_concat(i64 %oa1, i64 %kqm)
  %colonm = call i64 @rt_lit(ptr @.lit_colon)
  %oa3 = call i64 @rt_str_concat(i64 %oa2, i64 %colonm)
  %oa4 = call i64 @rt_str_concat(i64 %oa3, i64 %vtm)
  br label %obj_loop
obj_end:
  %oe = icmp eq i64 %cn2, 125
  br i1 %oe, label %obj_fin, label %obj_bad
obj_fin:
  %posof = load i64, ptr @.json_pos
  %npof = add i64 %posof, 1
  store i64 %npof, ptr @.json_pos
  %ocl2 = call i64 @rt_lit(ptr @.lit_obj_close)
  %ofin = call i64 @rt_str_concat(i64 %oacc, i64 %ocl2)
  %ofinn = call i64 @rt_json_node(i64 %ofin, i64 4)
  ret i64 %ofinn
obj_bad:
  store i64 1, ptr @.json_err
  %obe = call i64 @rt_empty_word()
  %obn = call i64 @rt_json_node(i64 %obe, i64 4)
  ret i64 %obn
}
define i64 @rt_json_get(i64 %jsonw, i64 %keyw) {
entry:
  call void @rt_json_init(i64 %jsonw)
  call void @rt_json_skip_ws()
  %c = call i64 @rt_json_peek()
  %iso = icmp eq i64 %c, 123
  br i1 %iso, label %open, label %fail
open:
  %pos = load i64, ptr @.json_pos
  %np = add i64 %pos, 1
  store i64 %np, ptr @.json_pos
  call void @rt_json_skip_ws()
  %c2 = call i64 @rt_json_peek()
  %closed = icmp eq i64 %c2, 125
  br i1 %closed, label %fail, label %first
first:
  br label %loop
loop:
  call void @rt_json_skip_ws()
  %ck = call i64 @rt_json_peek()
  %isq = icmp eq i64 %ck, 34
  br i1 %isq, label %key, label %fail
key:
  %k = call i64 @rt_json_parse_string()
  %same = call i64 @rt_str_eq(i64 %k, i64 %keyw)
  %match = icmp eq i64 %same, 5
  call void @rt_json_skip_ws()
  %cp = load i64, ptr @.json_pos
  %ncp = add i64 %cp, 1
  store i64 %ncp, ptr @.json_pos
  %v = call i64 @rt_json_parse_norm()
  br i1 %match, label %found, label %next
found:
  %t = call i64 @rt_json_node_text(i64 %v)
  ret i64 %t
next:
  call void @rt_json_skip_ws()
  %cn = call i64 @rt_json_peek()
  %comma = icmp eq i64 %cn, 44
  br i1 %comma, label %more, label %fail
more:
  %pm = load i64, ptr @.json_pos
  %npm = add i64 %pm, 1
  store i64 %npm, ptr @.json_pos
  br label %loop
fail:
  %e = call i64 @rt_empty_word()
  ret i64 %e
}
define i64 @rt_json_at(i64 %jsonw, i64 %indexw) {
entry:
  call void @rt_json_init(i64 %jsonw)
  %idx = call i64 @rt_unbox(i64 %indexw)
  call void @rt_json_skip_ws()
  %c = call i64 @rt_json_peek()
  %isa = icmp eq i64 %c, 91
  br i1 %isa, label %open, label %fail
open:
  %pos = load i64, ptr @.json_pos
  %np = add i64 %pos, 1
  store i64 %np, ptr @.json_pos
  call void @rt_json_skip_ws()
  %c2 = call i64 @rt_json_peek()
  %closed = icmp eq i64 %c2, 93
  br i1 %closed, label %fail, label %first
first:
  br label %loop
loop:
  %i = phi i64 [ 0, %first ], [ %inext, %more ]
  %v = call i64 @rt_json_parse_norm()
  %hit = icmp eq i64 %i, %idx
  br i1 %hit, label %found, label %next
found:
  %t = call i64 @rt_json_node_text(i64 %v)
  ret i64 %t
next:
  call void @rt_json_skip_ws()
  %cn = call i64 @rt_json_peek()
  %comma = icmp eq i64 %cn, 44
  br i1 %comma, label %more, label %fail
more:
  %pm = load i64, ptr @.json_pos
  %npm = add i64 %pm, 1
  store i64 %npm, ptr @.json_pos
  %inext = add i64 %i, 1
  br label %loop
fail:
  %e = call i64 @rt_empty_word()
  ret i64 %e
}

; ---------- dynamic type tests ----------
define i64 @rt_is_int_val(i64 %w) {
entry:
  %t = and i64 %w, 7
  %r = icmp eq i64 %t, 0
  %z = zext i1 %r to i64
  ret i64 %z
}
define i64 @rt_is_str(i64 %w) {
entry:
  %t = and i64 %w, 7
  %r = icmp eq i64 %t, 1
  %z = zext i1 %r to i64
  ret i64 %z
}
define i64 @rt_is_heap(i64 %w) {
entry:
  %t = and i64 %w, 7
  %r = icmp eq i64 %t, 3
  %z = zext i1 %r to i64
  ret i64 %z
}
define i64 @rt_is_rat_kind(i64 %w) {
entry:
  %h = call i64 @rt_is_heap(i64 %w)
  %ish = icmp ne i64 %h, 0
  br i1 %ish, label %chk, label %no
chk:
  %k = call i64 @rt_kind(i64 %w)
  %r = icmp eq i64 %k, 3000001
  %z = zext i1 %r to i64
  ret i64 %z
no:
  ret i64 0
}
define i64 @rt_is_nat(i64 %w) {
entry:
  %ii = call i64 @rt_is_int_val(i64 %w)
  %isi = icmp ne i64 %ii, 0
  br i1 %isi, label %asint, label %tryrat
asint:
  %n = call i64 @rt_unbox(i64 %w)
  %nn = icmp sge i64 %n, 0
  %z = zext i1 %nn to i64
  ret i64 %z
tryrat:
  %ir = call i64 @rt_is_rat_kind(i64 %w)
  %isr = icmp ne i64 %ir, 0
  br i1 %isr, label %asrat, label %no
asrat:
  %d = call i64 @rt_load_word(i64 %w, i64 2)
  %n2 = call i64 @rt_load_word(i64 %w, i64 1)
  %d1 = icmp eq i64 %d, 1
  %npos = icmp sge i64 %n2, 0
  %both = and i1 %d1, %npos
  %z2 = zext i1 %both to i64
  ret i64 %z2
no:
  ret i64 0
}
define i64 @rt_is_int_ty(i64 %w) {
entry:
  %ii = call i64 @rt_is_int_val(i64 %w)
  %isi = icmp ne i64 %ii, 0
  br i1 %isi, label %yes, label %tryrat
tryrat:
  %ir = call i64 @rt_is_rat_kind(i64 %w)
  %isr = icmp ne i64 %ir, 0
  br i1 %isr, label %asrat, label %no
asrat:
  %d = call i64 @rt_load_word(i64 %w, i64 2)
  %d1 = icmp eq i64 %d, 1
  %z = zext i1 %d1 to i64
  ret i64 %z
yes:
  ret i64 1
no:
  ret i64 0
}
define i64 @rt_is_rat_ty(i64 %w) {
entry:
  %ii = call i64 @rt_is_int_val(i64 %w)
  %isi = icmp ne i64 %ii, 0
  br i1 %isi, label %yes, label %tryrat
tryrat:
  %ir = call i64 @rt_is_rat_kind(i64 %w)
  ret i64 %ir
yes:
  ret i64 1
}
define i64 @rt_is_num_word(i64 %w) {
entry:
  %ii = call i64 @rt_is_int_val(i64 %w)
  %isi = icmp ne i64 %ii, 0
  br i1 %isi, label %yes, label %chk
chk:
  %ir = call i64 @rt_is_rat_kind(i64 %w)
  ret i64 %ir
yes:
  ret i64 1
}
define i64 @rt_is_bool(i64 %w) {
entry:
  %a = icmp eq i64 %w, 4
  %b = icmp eq i64 %w, 5
  %r = or i1 %a, %b
  %z = zext i1 %r to i64
  ret i64 %z
}
define i64 @rt_is_null_ty(i64 %w) {
entry:
  %r = icmp eq i64 %w, 6
  %z = zext i1 %r to i64
  ret i64 %z
}
define i64 @rt_is_struct_tag(i64 %w, i64 %tag) {
entry:
  %h = call i64 @rt_is_heap(i64 %w)
  %ish = icmp ne i64 %h, 0
  br i1 %ish, label %chk, label %no
chk:
  %k = call i64 @rt_kind(i64 %w)
  %ge = icmp sge i64 %k, 1000000
  %lt = icmp slt i64 %k, 2000000
  %isst = and i1 %ge, %lt
  br i1 %isst, label %cmp, label %no
cmp:
  %t = sub i64 %k, 1000000
  %r = icmp eq i64 %t, %tag
  %z = zext i1 %r to i64
  ret i64 %z
no:
  ret i64 0
}
define i64 @rt_is_tuple(i64 %w, i64 %arity) {
entry:
  %want = add i64 %arity, 2000000
  %h = call i64 @rt_is_heap(i64 %w)
  %ish = icmp ne i64 %h, 0
  br i1 %ish, label %chk, label %no
chk:
  %k = call i64 @rt_kind(i64 %w)
  %r = icmp eq i64 %k, %want
  %z = zext i1 %r to i64
  ret i64 %z
no:
  ret i64 0
}
define i64 @rt_tuple_get(i64 %w, i64 %i) {
entry:
  %j = add i64 %i, 1
  %r = call i64 @rt_load_word(i64 %w, i64 %j)
  ret i64 %r
}
define i64 @rt_is_trait(i64 %w) {
entry:
  %h = call i64 @rt_is_heap(i64 %w)
  %ish = icmp ne i64 %h, 0
  br i1 %ish, label %chk, label %no
chk:
  %k = call i64 @rt_kind(i64 %w)
  %r = icmp eq i64 %k, 6000000
  %z = zext i1 %r to i64
  ret i64 %z
no:
  ret i64 0
}
define i64 @rt_trait_has(i64 %w, i64 %idx) {
entry:
  %ist = call i64 @rt_is_trait(i64 %w)
  %is1 = icmp ne i64 %ist, 0
  br i1 %is1, label %chk, label %no
chk:
  %dict = call i64 @rt_load_word(i64 %w, i64 2)
  %j = add i64 %idx, 1
  %e = call i64 @rt_load_word(i64 %dict, i64 %j)
  %r = icmp ne i64 %e, 0
  %z = zext i1 %r to i64
  ret i64 %z
no:
  ret i64 0
}
define i64 @rt_is_fun(i64 %w) {
entry:
  %t = and i64 %w, 7
  %isf = icmp eq i64 %t, 2
  br i1 %isf, label %yes, label %chk
chk:
  %h = call i64 @rt_is_heap(i64 %w)
  %ish = icmp ne i64 %h, 0
  br i1 %ish, label %k, label %no
k:
  %kind = call i64 @rt_kind(i64 %w)
  %isclo = icmp eq i64 %kind, 5000001
  %isio = icmp eq i64 %kind, 4000001
  %r = or i1 %isclo, %isio
  %z = zext i1 %r to i64
  ret i64 %z
yes:
  ret i64 1
no:
  ret i64 0
}
define i64 @rt_truthy(i64 %w) {
entry:
  %t = and i64 %w, 7
  %isint = icmp eq i64 %t, 0
  br i1 %isint, label %asint, label %c1
asint:
  %n = call i64 @rt_unbox(i64 %w)
  %nz = icmp ne i64 %n, 0
  %z = zext i1 %nz to i64
  ret i64 %z
c1:
  %isstr = icmp eq i64 %t, 1
  br i1 %isstr, label %asstr, label %c2
asstr:
  %p = call ptr @rt_str_data(i64 %w)
  %l = call i64 @strlen(ptr %p)
  %nz2 = icmp ne i64 %l, 0
  %z2 = zext i1 %nz2 to i64
  ret i64 %z2
c2:
  %isfalse = icmp eq i64 %w, 4
  br i1 %isfalse, label %no, label %c3
c3:
  %isnull = icmp eq i64 %w, 6
  br i1 %isnull, label %no, label %c4
c4:
  %isheap = call i1 @rt_is_heap_tag(i64 %w)
  br i1 %isheap, label %kchk, label %yes
kchk:
  %k = call i64 @rt_kind(i64 %w)
  %israt = icmp eq i64 %k, 3000001
  br i1 %israt, label %zs, label %yes
zs:
  %zn = call i64 @rt_load_word(i64 %w, i64 1)
  %iszero = icmp eq i64 %zn, 0
  br i1 %iszero, label %no, label %yes
yes:
  ret i64 1
no:
  ret i64 0
}

; ---------- numeric dispatch ----------
define i1 @rt_int_p(i64 %w) {
entry:
  %t = and i64 %w, 7
  %r = icmp eq i64 %t, 0
  ret i1 %r
}
define i64 @rt_num_add(i64 %a, i64 %b) {
entry:
  %ia = call i1 @rt_int_p(i64 %a)
  %ib = call i1 @rt_int_p(i64 %b)
  %both = and i1 %ia, %ib
  br i1 %both, label %ints, label %rats
ints:
  %r = call i64 @rt_add_int(i64 %a, i64 %b)
  ret i64 %r
rats:
  %r2 = call i64 @rt_rat_add(i64 %a, i64 %b)
  ret i64 %r2
}
define i64 @rt_num_sub(i64 %a, i64 %b) {
entry:
  %ia = call i1 @rt_int_p(i64 %a)
  %ib = call i1 @rt_int_p(i64 %b)
  %both = and i1 %ia, %ib
  br i1 %both, label %ints, label %rats
ints:
  %r = call i64 @rt_sub_int(i64 %a, i64 %b)
  ret i64 %r
rats:
  %r2 = call i64 @rt_rat_sub(i64 %a, i64 %b)
  ret i64 %r2
}
define i64 @rt_num_mul(i64 %a, i64 %b) {
entry:
  %ia = call i1 @rt_int_p(i64 %a)
  %ib = call i1 @rt_int_p(i64 %b)
  %both = and i1 %ia, %ib
  br i1 %both, label %ints, label %rats
ints:
  %r = call i64 @rt_mul_int(i64 %a, i64 %b)
  ret i64 %r
rats:
  %r2 = call i64 @rt_rat_mul(i64 %a, i64 %b)
  ret i64 %r2
}
define i64 @rt_num_div(i64 %a, i64 %b) {
entry:
  %ia = call i1 @rt_int_p(i64 %a)
  %ib = call i1 @rt_int_p(i64 %b)
  %both = and i1 %ia, %ib
  br i1 %both, label %ints, label %rats
ints:
  %r = call i64 @rt_div_int(i64 %a, i64 %b)
  ret i64 %r
rats:
  %r2 = call i64 @rt_rat_div(i64 %a, i64 %b)
  ret i64 %r2
}
define i64 @rt_num_ratdiv(i64 %a, i64 %b) {
entry:
  %r = call i64 @rt_rat_div(i64 %a, i64 %b)
  ret i64 %r
}
define i64 @rt_num_mod(i64 %a, i64 %b) {
entry:
  %ia = call i1 @rt_int_p(i64 %a)
  %ib = call i1 @rt_int_p(i64 %b)
  %both = and i1 %ia, %ib
  br i1 %both, label %ints, label %bad
ints:
  %r = call i64 @rt_mod_int(i64 %a, i64 %b)
  ret i64 %r
bad:
  call void @rt_match_fail()
  unreachable
}
define i64 @rt_num_cmp(i64 %a, i64 %b) {
entry:
  %ia = call i1 @rt_int_p(i64 %a)
  %ib = call i1 @rt_int_p(i64 %b)
  %both = and i1 %ia, %ib
  br i1 %both, label %ints, label %c1
ints:
  %x = call i64 @rt_unbox(i64 %a)
  %y = call i64 @rt_unbox(i64 %b)
  %lt = icmp slt i64 %x, %y
  %gt = icmp sgt i64 %x, %y
  %r = select i1 %lt, i64 -1, i64 0
  %r2 = select i1 %gt, i64 1, i64 %r
  ret i64 %r2
c1:
  %sa = call i64 @rt_is_str(i64 %a)
  %sb = call i64 @rt_is_str(i64 %b)
  %s1 = icmp ne i64 %sa, 0
  %s2 = icmp ne i64 %sb, 0
  %ss = and i1 %s1, %s2
  br i1 %ss, label %strcmp, label %c2
strcmp:
  %c = call i32 @rt_str_cmp(i64 %a, i64 %b)
  %ci = sext i32 %c to i64
  %neg = icmp slt i64 %ci, 0
  %pos = icmp sgt i64 %ci, 0
  %r3 = select i1 %neg, i64 -1, i64 0
  %r4 = select i1 %pos, i64 1, i64 %r3
  ret i64 %r4
c2:
  %na = call i64 @rt_is_num_word(i64 %a)
  %nb = call i64 @rt_is_num_word(i64 %b)
  %n1 = icmp ne i64 %na, 0
  %n2 = icmp ne i64 %nb, 0
  %nn = and i1 %n1, %n2
  br i1 %nn, label %ratcmp, label %ptrcmp
ratcmp:
  %rc = call i64 @rt_num_cmp_rat(i64 %a, i64 %b)
  ret i64 %rc
ptrcmp:
  %pe = icmp eq i64 %a, %b
  %pl = icmp slt i64 %a, %b
  %pr = select i1 %pe, i64 0, i64 1
  %pr2 = select i1 %pl, i64 -1, i64 %pr
  ret i64 %pr2
}
define i64 @rt_num_cmp_rat(i64 %a, i64 %b) {
entry:
  %an = call i128 @rt_rat_num128(i64 %a)
  %ad = call i128 @rt_rat_den128(i64 %a)
  %bn = call i128 @rt_rat_num128(i64 %b)
  %bd = call i128 @rt_rat_den128(i64 %b)
  %l = mul i128 %an, %bd
  %r = mul i128 %bn, %ad
  %lt = icmp slt i128 %l, %r
  %gt = icmp sgt i128 %l, %r
  %x = select i1 %lt, i64 -1, i64 0
  %y = select i1 %gt, i64 1, i64 %x
  ret i64 %y
}
define i64 @rt_cmp_result(i64 %c, i64 %mode) {
entry:
  switch i64 %mode, label %eq [
    i64 0, label %lt
    i64 1, label %le
    i64 2, label %gt
    i64 3, label %ge
    i64 4, label %eq
    i64 5, label %ne
  ]
lt:
  %a = icmp slt i64 %c, 0
  %aw = select i1 %a, i64 5, i64 4
  ret i64 %aw
le:
  %b = icmp sle i64 %c, 0
  %bw = select i1 %b, i64 5, i64 4
  ret i64 %bw
gt:
  %d = icmp sgt i64 %c, 0
  %dw = select i1 %d, i64 5, i64 4
  ret i64 %dw
ge:
  %e = icmp sge i64 %c, 0
  %ew = select i1 %e, i64 5, i64 4
  ret i64 %ew
eq:
  %f = icmp eq i64 %c, 0
  %fw = select i1 %f, i64 5, i64 4
  ret i64 %fw
ne:
  %g = icmp ne i64 %c, 0
  %gw = select i1 %g, i64 5, i64 4
  ret i64 %gw
}
define i64 @rt_num_eq(i64 %a, i64 %b) {
entry:
  %c = call i64 @rt_num_cmp(i64 %a, i64 %b)
  %r = call i64 @rt_cmp_result(i64 %c, i64 4)
  ret i64 %r
}
define i64 @rt_num_ne(i64 %a, i64 %b) {
entry:
  %c = call i64 @rt_num_cmp(i64 %a, i64 %b)
  %r = call i64 @rt_cmp_result(i64 %c, i64 5)
  ret i64 %r
}
define i64 @rt_num_lt(i64 %a, i64 %b) {
entry:
  %c = call i64 @rt_num_cmp(i64 %a, i64 %b)
  %r = call i64 @rt_cmp_result(i64 %c, i64 0)
  ret i64 %r
}
define i64 @rt_num_le(i64 %a, i64 %b) {
entry:
  %c = call i64 @rt_num_cmp(i64 %a, i64 %b)
  %r = call i64 @rt_cmp_result(i64 %c, i64 1)
  ret i64 %r
}
define i64 @rt_num_gt(i64 %a, i64 %b) {
entry:
  %c = call i64 @rt_num_cmp(i64 %a, i64 %b)
  %r = call i64 @rt_cmp_result(i64 %c, i64 2)
  ret i64 %r
}
define i64 @rt_num_ge(i64 %a, i64 %b) {
entry:
  %c = call i64 @rt_num_cmp(i64 %a, i64 %b)
  %r = call i64 @rt_cmp_result(i64 %c, i64 3)
  ret i64 %r
}
define i64 @rt_closure_fn(i64 %clo) {
entry:
  %r = call i64 @rt_load_word(i64 %clo, i64 2)
  ret i64 %r
}
define i64 @rt_kind_if_struct(i64 %w) {
entry:
  %h = call i64 @rt_is_heap(i64 %w)
  %ish = icmp ne i64 %h, 0
  br i1 %ish, label %chk, label %no
chk:
  %k = call i64 @rt_kind(i64 %w)
  %ge = icmp sge i64 %k, 1000000
  %lt = icmp slt i64 %k, 2000000
  %isst = and i1 %ge, %lt
  br i1 %isst, label %yes, label %no
yes:
  %tag = sub i64 %k, 1000000
  ret i64 %tag
no:
  ret i64 -1
}
define i64 @rt_mk0(i64 %tag) {
entry:
  %k = add i64 %tag, 1000000
  %o = call i64 @rt_make_struct0(i64 %k)
  ret i64 %o
}
define i64 @rt_mk1(i64 %tag, i64 %a) {
entry:
  %k = add i64 %tag, 1000000
  %o = call i64 @rt_make_struct1(i64 %k, i64 %a)
  ret i64 %o
}
define i64 @rt_mk2(i64 %tag, i64 %a, i64 %b) {
entry:
  %k = add i64 %tag, 1000000
  %o = call i64 @rt_make_struct2(i64 %k, i64 %a, i64 %b)
  ret i64 %o
}

; ---------- IO interpreter ----------
define i64 @rt_env(ptr %env, i64 %i) {
entry:
  %e = ptrtoint ptr %env to i64
  %j = add i64 %i, 2
  %v = call i64 @rt_load_word(i64 %e, i64 %j)
  ret i64 %v
}
define i64 @rt_run_io_raw(i64 %io) {
entry:
  %p = call ptr @rt_ptr_of(i64 %io)
  %g = getelementptr i8, ptr %p, i64 8
  %fp = load i64, ptr %g
  %fpp = inttoptr i64 %fp to ptr
  %r = call i64 %fpp(ptr %p)
  ret i64 %r
}
define i64 @rt_run_io(i64 %io) {
entry:
  store i64 0, ptr @.io_failed
  %r = call i64 @rt_run_io_raw(i64 %io)
  ret i64 %r
}
define i64 @rt_io_failed_p() {
entry:
  %f = load i64, ptr @.io_failed
  ret i64 %f
}
define i64 @rt_io_err_word() {
entry:
  %e = load i64, ptr @.io_err
  ret i64 %e
}
define i64 @rt_io_mark_fail(i64 %msg) {
entry:
  store i64 1, ptr @.io_failed
  store i64 %msg, ptr @.io_err
  ret i64 6
}
define i64 @rt_io_pure(ptr %env) {
entry:
  %v = call i64 @rt_env(ptr %env, i64 0)
  ret i64 %v
}
define i64 @rt_io_print(ptr %env) {
entry:
  %v = call i64 @rt_env(ptr %env, i64 0)
  call void @rt_print_value(i64 %v)
  ret i64 6
}
define i64 @rt_io_fail(ptr %env) {
entry:
  %m = call i64 @rt_env(ptr %env, i64 0)
  %r = call i64 @rt_io_mark_fail(i64 %m)
  ret i64 %r
}
define i64 @rt_io_then(ptr %env) {
entry:
  %a = call i64 @rt_env(ptr %env, i64 0)
  %b = call i64 @rt_env(ptr %env, i64 1)
  %ra = call i64 @rt_run_io_raw(i64 %a)
  %f = load i64, ptr @.io_failed
  %bad = icmp ne i64 %f, 0
  br i1 %bad, label %prop, label %cont
prop:
  ret i64 6
cont:
  %rb = call i64 @rt_run_io_raw(i64 %b)
  ret i64 %rb
}
define i64 @rt_io_bind(ptr %env) {
entry:
  %a = call i64 @rt_env(ptr %env, i64 0)
  %clo = call i64 @rt_env(ptr %env, i64 1)
  %v = call i64 @rt_run_io_raw(i64 %a)
  %f = load i64, ptr @.io_failed
  %bad = icmp ne i64 %f, 0
  br i1 %bad, label %prop, label %cont
prop:
  ret i64 6
cont:
  %next = call i64 @rt_apply1(i64 %clo, i64 %v)
  %r = call i64 @rt_run_io_raw(i64 %next)
  ret i64 %r
}
define i64 @rt_io_read_line(ptr %env) {
entry:
  %r = call i64 @rt_read_line()
  ret i64 %r
}
define i64 @rt_io_read_file(ptr %env) {
entry:
  %path = call i64 @rt_env(ptr %env, i64 0)
  %fd = call i64 @rt_open_read(i64 %path)
  %bad = icmp slt i64 %fd, 0
  br i1 %bad, label %fail, label %ok
fail:
  %e = call i64 @rt_empty_word()
  ret i64 %e
ok:
  %data = call i64 @rt_read_all_fd(i64 %fd)
  %c = call i32 @close(i64 %fd)
  ret i64 %data
}
define i64 @rt_io_write_file(ptr %env) {
entry:
  %path = call i64 @rt_env(ptr %env, i64 0)
  %data = call i64 @rt_env(ptr %env, i64 1)
  %fd = call i64 @rt_open_write(i64 %path)
  %bad = icmp slt i64 %fd, 0
  br i1 %bad, label %fail, label %ok
fail:
  ret i64 6
ok:
  %w = call i64 @rt_write_all_fd(i64 %fd, i64 %data)
  %c = call i32 @close(i64 %fd)
  ret i64 6
}
define i64 @rt_io_read_file_result(ptr %env) {
entry:
  %path = call i64 @rt_env(ptr %env, i64 0)
  %oktag = call i64 @rt_env(ptr %env, i64 1)
  %errtag = call i64 @rt_env(ptr %env, i64 2)
  %fd = call i64 @rt_open_read(i64 %path)
  %bad = icmp slt i64 %fd, 0
  br i1 %bad, label %fail, label %ok
fail:
  %emsg = call i64 @rt_errno_str()
  %err = call i64 @rt_mk1(i64 %errtag, i64 %emsg)
  ret i64 %err
ok:
  %data = call i64 @rt_read_all_fd(i64 %fd)
  %c = call i32 @close(i64 %fd)
  %res = call i64 @rt_mk1(i64 %oktag, i64 %data)
  ret i64 %res
}
define i64 @rt_io_write_file_result(ptr %env) {
entry:
  %path = call i64 @rt_env(ptr %env, i64 0)
  %data = call i64 @rt_env(ptr %env, i64 1)
  %oktag = call i64 @rt_env(ptr %env, i64 2)
  %errtag = call i64 @rt_env(ptr %env, i64 3)
  %fd = call i64 @rt_open_write(i64 %path)
  %bad = icmp slt i64 %fd, 0
  br i1 %bad, label %fail, label %ok
fail:
  %emsg = call i64 @rt_errno_str()
  %err = call i64 @rt_mk1(i64 %errtag, i64 %emsg)
  ret i64 %err
ok:
  %w = call i64 @rt_write_all_fd(i64 %fd, i64 %data)
  %c = call i32 @close(i64 %fd)
  %res = call i64 @rt_mk1(i64 %oktag, i64 6)
  ret i64 %res
}
define i64 @rt_io_now(ptr %env) {
entry:
  %r = call i64 @rt_now_word()
  ret i64 %r
}
define i64 @rt_io_rand(ptr %env) {
entry:
  %r = call i64 @rt_rand_rat()
  ret i64 %r
}
define i64 @rt_io_delay(ptr %env) {
entry:
  %ms = call i64 @rt_env(ptr %env, i64 0)
  %v = call i64 @rt_env(ptr %env, i64 1)
  %msv = call i64 @rt_unbox(i64 %ms)
  call void @rt_sleep_ms(i64 %msv)
  ret i64 %v
}
define i64 @rt_io_ok(ptr %env) {
entry:
  %v = call i64 @rt_env(ptr %env, i64 0)
  %tag = call i64 @rt_env(ptr %env, i64 1)
  %r = call i64 @rt_mk1(i64 %tag, i64 %v)
  ret i64 %r
}
define i64 @rt_io_result_fail(ptr %env) {
entry:
  %m = call i64 @rt_env(ptr %env, i64 0)
  %tag = call i64 @rt_env(ptr %env, i64 1)
  %r = call i64 @rt_mk1(i64 %tag, i64 %m)
  ret i64 %r
}
define i64 @rt_io_timeout(ptr %env) {
entry:
  %ms = call i64 @rt_env(ptr %env, i64 0)
  %act = call i64 @rt_env(ptr %env, i64 1)
  %oktag = call i64 @rt_env(ptr %env, i64 2)
  %errtag = call i64 @rt_env(ptr %env, i64 3)
  %msv = call i64 @rt_unbox(i64 %ms)
  %t0 = call i64 @rt_now_ms_raw()
  %v = call i64 @rt_run_io_raw(i64 %act)
  %t1 = call i64 @rt_now_ms_raw()
  %el = sub i64 %t1, %t0
  %f = load i64, ptr @.io_failed
  %bad = icmp ne i64 %f, 0
  br i1 %bad, label %failed, label %chk
failed:
  %e = load i64, ptr @.io_err
  %er = call i64 @rt_mk1(i64 %errtag, i64 %e)
  ret i64 %er
chk:
  %late = icmp sgt i64 %el, %msv
  br i1 %late, label %timeout, label %done
timeout:
  %tm = call i64 @rt_str_from_cstr(ptr @.timeout_c)
  %tr = call i64 @rt_mk1(i64 %errtag, i64 %tm)
  ret i64 %tr
done:
  %ok = call i64 @rt_mk1(i64 %oktag, i64 %v)
  ret i64 %ok
}
define i64 @rt_is_cancelable(i64 %io) {
entry:
  %p = call ptr @rt_ptr_of(i64 %io)
  %g = getelementptr i8, ptr %p, i64 8
  %fp = load i64, ptr %g
  %d = ptrtoint ptr @rt_io_delay to i64
  %t = ptrtoint ptr @rt_io_then to i64
  %b = ptrtoint ptr @rt_io_bind to i64
  %p2 = ptrtoint ptr @rt_io_par2 to i64
  %pa = ptrtoint ptr @rt_io_par_all to i64
  %pm = ptrtoint ptr @rt_io_par_map to i64
  %ws = ptrtoint ptr @rt_io_with_stream to i64
  %sc = ptrtoint ptr @rt_io_scope to i64
  %fi = ptrtoint ptr @rt_io_finally to i64
  %r2 = ptrtoint ptr @rt_io_race2 to i64
  %ra = ptrtoint ptr @rt_io_race_all to i64
  %c1 = icmp eq i64 %fp, %d
  %c2 = icmp eq i64 %fp, %t
  %c3 = icmp eq i64 %fp, %b
  %c4 = icmp eq i64 %fp, %p2
  %c5 = icmp eq i64 %fp, %pa
  %c6 = icmp eq i64 %fp, %pm
  %c7 = icmp eq i64 %fp, %ws
  %c8 = icmp eq i64 %fp, %sc
  %c9 = icmp eq i64 %fp, %fi
  %c10 = icmp eq i64 %fp, %r2
  %c11 = icmp eq i64 %fp, %ra
  %o1 = or i1 %c1, %c2
  %o2 = or i1 %o1, %c3
  %o3 = or i1 %o2, %c4
  %o4 = or i1 %o3, %c5
  %o5 = or i1 %o4, %c6
  %o6 = or i1 %o5, %c7
  %o7 = or i1 %o6, %c8
  %o8 = or i1 %o7, %c9
  %o9 = or i1 %o8, %c10
  %o10 = or i1 %o9, %c11
  %z = zext i1 %o10 to i64
  ret i64 %z
}
define i64 @rt_io_cancel_after(ptr %env) {
entry:
  %ms = call i64 @rt_env(ptr %env, i64 0)
  %act = call i64 @rt_env(ptr %env, i64 1)
  %oktag = call i64 @rt_env(ptr %env, i64 2)
  %errtag = call i64 @rt_env(ptr %env, i64 3)
  %can = call i64 @rt_is_cancelable(i64 %act)
  %yes = icmp ne i64 %can, 0
  br i1 %yes, label %ok, label %no
ok:
  %r = call i64 @rt_mk1(i64 %oktag, i64 6)
  ret i64 %r
no:
  %m = call i64 @rt_str_from_cstr(ptr @.not_cancelable_c)
  %e = call i64 @rt_mk1(i64 %errtag, i64 %m)
  ret i64 %e
}

; ---------- threads & scope ----------
define ptr @rt_thread_main(ptr %arg) {
entry:
  %thunk = load i64, ptr %arg
  %bp = getelementptr i8, ptr %arg, i64 8
  %box = load i64, ptr %bp
  store i64 0, ptr @.io_failed
  %v = call i64 @rt_run_io_raw(i64 %thunk)
  %f = load i64, ptr @.io_failed
  %e = load i64, ptr @.io_err
  call void @rt_store_word(i64 %box, i64 4, i64 %v)
  call void @rt_store_word(i64 %box, i64 2, i64 %f)
  call void @rt_store_word(i64 %box, i64 3, i64 %e)
  call void @rt_store_word(i64 %box, i64 1, i64 1)
  ret ptr null
}
define i64 @rt_spawn(i64 %thunk) {
entry:
  %box = call i64 @rt_alloc_words(i64 6)
  call void @rt_store_word(i64 %box, i64 0, i64 3000014)
  %arg = call ptr @malloc(i64 16)
  store i64 %thunk, ptr %arg
  %bp = getelementptr i8, ptr %arg, i64 8
  store i64 %box, ptr %bp
  %tidp = alloca i64
  store i64 0, ptr %tidp
  %rc = call i32 @pthread_create(ptr %tidp, ptr null, ptr @rt_thread_main, ptr %arg)
  %tid = load i64, ptr %tidp
  %tw = call i64 @rt_alloc_words(i64 4)
  call void @rt_store_word(i64 %tw, i64 0, i64 3000015)
  call void @rt_store_word(i64 %tw, i64 1, i64 %tid)
  call void @rt_store_word(i64 %tw, i64 2, i64 %box)
  call void @rt_store_word(i64 %tw, i64 3, i64 0)
  call void @rt_scope_track(i64 %tw)
  ret i64 %tw
}
define i64 @rt_box_of(i64 %tw) {
entry:
  %r = call i64 @rt_load_word(i64 %tw, i64 2)
  ret i64 %r
}
define i64 @rt_thread_done(i64 %tw) {
entry:
  %box = call i64 @rt_box_of(i64 %tw)
  %d = call i64 @rt_load_word(i64 %box, i64 1)
  ret i64 %d
}
define i64 @rt_thread_join(i64 %tw) {
entry:
  %j = call i64 @rt_load_word(i64 %tw, i64 3)
  %box = call i64 @rt_box_of(i64 %tw)
  %done = icmp ne i64 %j, 0
  br i1 %done, label %already, label %dojoin
already:
  ret i64 %box
dojoin:
  %tid = call i64 @rt_load_word(i64 %tw, i64 1)
  %rc = call i32 @pthread_join(i64 %tid, ptr null)
  call void @rt_store_word(i64 %tw, i64 3, i64 1)
  ret i64 %box
}
define void @rt_thread_cancel(i64 %tw) {
entry:
  %d = call i64 @rt_thread_done(i64 %tw)
  %isdone = icmp ne i64 %d, 0
  br i1 %isdone, label %ret, label %go
go:
  %tid = call i64 @rt_load_word(i64 %tw, i64 1)
  %rc = call i32 @pthread_cancel(i64 %tid)
  %box = call i64 @rt_thread_join(i64 %tw)
  %d2 = call i64 @rt_load_word(i64 %box, i64 1)
  %done2 = icmp ne i64 %d2, 0
  br i1 %done2, label %ret, label %mark
mark:
  %cw = call i64 @rt_str_from_cstr(ptr @.cancelled_c)
  call void @rt_store_word(i64 %box, i64 2, i64 1)
  call void @rt_store_word(i64 %box, i64 3, i64 %cw)
  call void @rt_store_word(i64 %box, i64 1, i64 1)
  br label %ret
ret:
  ret void
}
define i64 @rt_wait_done(i64 %tw, i64 %ms) {
entry:
  %t0 = call i64 @rt_now_ms_raw()
  br label %loop
loop:
  %d = call i64 @rt_thread_done(i64 %tw)
  %isd = icmp ne i64 %d, 0
  br i1 %isd, label %yes, label %chk
chk:
  %t1 = call i64 @rt_now_ms_raw()
  %el = sub i64 %t1, %t0
  %over = icmp sge i64 %el, %ms
  br i1 %over, label %no, label %sleep
sleep:
  %left = sub i64 %ms, %el
  %step = select i1 false, i64 0, i64 2
  %do2 = icmp sgt i64 %left, 2
  %amt = select i1 %do2, i64 2, i64 %left
  call void @rt_sleep_ms(i64 %amt)
  br label %loop
yes:
  ret i64 1
no:
  ret i64 0
}
define void @rt_scope_track(i64 %tw) {
entry:
  %scope = load i64, ptr @.scope_cur
  %has = icmp ne i64 %scope, 0
  br i1 %has, label %go, label %ret
go:
  %len = call i64 @rt_load_word(i64 %scope, i64 2)
  %cap = call i64 @rt_load_word(i64 %scope, i64 1)
  %full = icmp sge i64 %len, %cap
  br i1 %full, label %grow, label %store
grow:
  %ncap = mul i64 %cap, 2
  %arrw = call i64 @rt_load_word(i64 %scope, i64 3)
  %arrp = inttoptr i64 %arrw to ptr
  %bytes = mul i64 %ncap, 8
  %nb = call ptr @realloc(ptr %arrp, i64 %bytes)
  %nbw = ptrtoint ptr %nb to i64
  call void @rt_store_word(i64 %scope, i64 3, i64 %nbw)
  call void @rt_store_word(i64 %scope, i64 1, i64 %ncap)
  br label %store
store:
  %arrw2 = call i64 @rt_load_word(i64 %scope, i64 3)
  %arrp2 = inttoptr i64 %arrw2 to ptr
  %off = mul i64 %len, 8
  %dst = getelementptr i8, ptr %arrp2, i64 %off
  store i64 %tw, ptr %dst
  %nlen = add i64 %len, 1
  call void @rt_store_word(i64 %scope, i64 2, i64 %nlen)
  br label %ret
ret:
  ret void
}
define i64 @rt_scope_new() {
entry:
  %o = call i64 @rt_alloc_words(i64 4)
  call void @rt_store_word(i64 %o, i64 0, i64 3000016)
  call void @rt_store_word(i64 %o, i64 1, i64 16)
  call void @rt_store_word(i64 %o, i64 2, i64 0)
  %arr = call ptr @malloc(i64 128)
  %aw = ptrtoint ptr %arr to i64
  call void @rt_store_word(i64 %o, i64 3, i64 %aw)
  ret i64 %o
}
define i64 @rt_io_scope(ptr %env) {
entry:
  %bodyact = call i64 @rt_env(ptr %env, i64 0)
  %old = load i64, ptr @.scope_cur
  %scope = call i64 @rt_scope_new()
  store i64 %scope, ptr @.scope_cur
  store i64 0, ptr @.io_failed
  %v = call i64 @rt_run_io_raw(i64 %bodyact)
  %f = load i64, ptr @.io_failed
  %e = load i64, ptr @.io_err
  store i64 %old, ptr @.scope_cur
  %len = call i64 @rt_load_word(i64 %scope, i64 2)
  %arrw = call i64 @rt_load_word(i64 %scope, i64 3)
  %arrp = inttoptr i64 %arrw to ptr
  br label %loop
loop:
  %i = phi i64 [ 0, %entry ], [ %inext, %next ]
  %done = icmp sge i64 %i, %len
  br i1 %done, label %exit, label %body
body:
  %off = mul i64 %i, 8
  %src = getelementptr i8, ptr %arrp, i64 %off
  %tw = load i64, ptr %src
  %d = call i64 @rt_thread_done(i64 %tw)
  %isd = icmp ne i64 %d, 0
  br i1 %isd, label %next, label %cancel
cancel:
  call void @rt_thread_cancel(i64 %tw)
  br label %next
next:
  %inext = add i64 %i, 1
  br label %loop
exit:
  store i64 %f, ptr @.io_failed
  store i64 %e, ptr @.io_err
  ret i64 %v
}
define i64 @rt_io_finally(ptr %env) {
entry:
  %act = call i64 @rt_env(ptr %env, i64 0)
  %clean = call i64 @rt_env(ptr %env, i64 1)
  store i64 0, ptr @.io_failed
  %v = call i64 @rt_run_io_raw(i64 %act)
  %f = load i64, ptr @.io_failed
  %e = load i64, ptr @.io_err
  store i64 0, ptr @.io_failed
  %cv = call i64 @rt_run_io_raw(i64 %clean)
  store i64 %f, ptr @.io_failed
  store i64 %e, ptr @.io_err
  ret i64 %v
}
define i64 @rt_io_with_stream(ptr %env) {
entry:
  %stream = call i64 @rt_env(ptr %env, i64 0)
  %body = call i64 @rt_env(ptr %env, i64 1)
  %thunk = call i64 @rt_apply1(i64 %body, i64 %stream)
  store i64 0, ptr @.io_failed
  %v = call i64 @rt_run_io_raw(i64 %thunk)
  %f = load i64, ptr @.io_failed
  %e = load i64, ptr @.io_err
  call void @rt_close_stream_word(i64 %stream)
  store i64 %f, ptr @.io_failed
  store i64 %e, ptr @.io_err
  ret i64 %v
}
define i64 @rt_list_count(i64 %list, i64 %nilTag, i64 %consTag) {
entry:
  br label %loop
loop:
  %cur = phi i64 [ %list, %entry ], [ %tail, %next ]
  %n = phi i64 [ 0, %entry ], [ %nnext, %next ]
  %h = call i64 @rt_is_heap(i64 %cur)
  %ish = icmp ne i64 %h, 0
  br i1 %ish, label %chk, label %done
chk:
  %k = sub i64 %nilTag, 1000000
  %kk = call i64 @rt_kind(i64 %cur)
  %ct = add i64 %consTag, 1000000
  %iscon = icmp eq i64 %kk, %ct
  br i1 %iscon, label %next, label %done
next:
  %tail = call i64 @rt_load_word(i64 %cur, i64 2)
  %nnext = add i64 %n, 1
  br label %loop
done:
  ret i64 %n
}
define i64 @rt_list_to_array(i64 %list, i64 %nilTag, i64 %consTag, i64 %count) {
entry:
  %arr = call i64 @rt_alloc_array(i64 %count)
  br label %loop
loop:
  %cur = phi i64 [ %list, %entry ], [ %tail, %next ]
  %i = phi i64 [ 0, %entry ], [ %inext, %next ]
  %remain = icmp slt i64 %i, %count
  br i1 %remain, label %chk, label %done
chk:
  %h = call i64 @rt_is_heap(i64 %cur)
  %ish = icmp ne i64 %h, 0
  br i1 %ish, label %ck, label %done
ck:
  %kk = call i64 @rt_kind(i64 %cur)
  %ct = add i64 %consTag, 1000000
  %iscon = icmp eq i64 %kk, %ct
  br i1 %iscon, label %next, label %done
next:
  %head = call i64 @rt_load_word(i64 %cur, i64 1)
  call void @rt_array_set(i64 %arr, i64 %i, i64 %head)
  %tail = call i64 @rt_load_word(i64 %cur, i64 2)
  %inext = add i64 %i, 1
  br label %loop
done:
  ret i64 %arr
}
define i64 @rt_par_join_all(i64 %thunks, i64 %count, i64 %oktag, i64 %errtag, i64 %niltag, i64 %constag) {
entry:
  %threads = call i64 @rt_alloc_array(i64 %count)
  br label %spawnloop
spawnloop:
  %i = phi i64 [ 0, %entry ], [ %inext, %snext ]
  %more = icmp slt i64 %i, %count
  br i1 %more, label %sbody, label %joined
sbody:
  %th = call i64 @rt_array_get(i64 %thunks, i64 %i)
  %tw = call i64 @rt_spawn(i64 %th)
  call void @rt_array_set(i64 %threads, i64 %i, i64 %tw)
  br label %snext
snext:
  %inext = add i64 %i, 1
  br label %spawnloop
joined:
  %boxes = call i64 @rt_alloc_array(i64 %count)
  br label %joinloop
joinloop:
  %j = phi i64 [ 0, %joined ], [ %jnext, %jnextb ]
  %jmore = icmp slt i64 %j, %count
  br i1 %jmore, label %jbody, label %check1
jbody:
  %tw2 = call i64 @rt_array_get(i64 %threads, i64 %j)
  %box = call i64 @rt_thread_join(i64 %tw2)
  call void @rt_array_set(i64 %boxes, i64 %j, i64 %box)
  br label %jnextb
jnextb:
  %jnext = add i64 %j, 1
  br label %joinloop
check1:
  br label %scanloop
scanloop:
  %s = phi i64 [ 0, %check1 ], [ %snext2v, %snextb ]
  %smore = icmp slt i64 %s, %count
  br i1 %smore, label %sbody2, label %typed
sbody2:
  %bx = call i64 @rt_array_get(i64 %boxes, i64 %s)
  %bf = call i64 @rt_load_word(i64 %bx, i64 2)
  %bad = icmp ne i64 %bf, 0
  br i1 %bad, label %failret, label %snextb
failret:
  %em = call i64 @rt_load_word(i64 %bx, i64 3)
  %er = call i64 @rt_mk1(i64 %errtag, i64 %em)
  ret i64 %er
snextb:
  %snext2v = add i64 %s, 1
  br label %scanloop
typed:
  br label %tloop
tloop:
  %u = phi i64 [ 0, %typed ], [ %unext, %tbody ]
  %umore = icmp slt i64 %u, %count
  br i1 %umore, label %tbody, label %build
tbody:
  %bx2 = call i64 @rt_array_get(i64 %boxes, i64 %u)
  %rv = call i64 @rt_load_word(i64 %bx2, i64 4)
  %rk = call i64 @rt_kind(i64 %rv)
  %etk = add i64 %errtag, 1000000
  %iserr = icmp eq i64 %rk, %etk
  br i1 %iserr, label %errret, label %tnext
errret:
  %e2 = call i64 @rt_load_word(i64 %rv, i64 1)
  %er2 = call i64 @rt_mk1(i64 %errtag, i64 %e2)
  ret i64 %er2
tnext:
  %unext = add i64 %u, 1
  br label %tloop
build:
  %vals = call i64 @rt_alloc_array(i64 %count)
  br label %bloop
bloop:
  %q = phi i64 [ 0, %build ], [ %qnext, %bnext ]
  %qmore = icmp slt i64 %q, %count
  br i1 %qmore, label %bbody, label %bfin
bbody:
  %bx3 = call i64 @rt_array_get(i64 %boxes, i64 %q)
  %rv3 = call i64 @rt_load_word(i64 %bx3, i64 2)
  %v3 = call i64 @rt_load_word(i64 %bx3, i64 4)
  %h3 = call i64 @rt_is_heap(i64 %v3)
  %ish3 = icmp ne i64 %h3, 0
  br i1 %ish3, label %unwrap, label %storev
unwrap:
  %uv = call i64 @rt_load_word(i64 %v3, i64 1)
  br label %storev
storev:
  %finv = phi i64 [ %uv, %unwrap ], [ %v3, %storev0 ]
  br label %bnext
storev0:
  br label %storev
bnext:
  call void @rt_array_set(i64 %vals, i64 %q, i64 %finv)
  %qnext = add i64 %q, 1
  br label %bloop
bfin:
  %lst = call i64 @rt_list_from_array(i64 %vals, i64 %niltag, i64 %constag)
  %ok = call i64 @rt_mk1(i64 %oktag, i64 %lst)
  ret i64 %ok
}
define i64 @rt_io_par2(ptr %env) {
entry:
  %a = call i64 @rt_env(ptr %env, i64 0)
  %b = call i64 @rt_env(ptr %env, i64 1)
  %oktag = call i64 @rt_env(ptr %env, i64 2)
  %errtag = call i64 @rt_env(ptr %env, i64 3)
  %pairtag = call i64 @rt_env(ptr %env, i64 4)
  %typed = call i64 @rt_env(ptr %env, i64 5)
  %ta = call i64 @rt_spawn(i64 %a)
  %tb = call i64 @rt_spawn(i64 %b)
  %ba = call i64 @rt_thread_join(i64 %ta)
  %bb = call i64 @rt_thread_join(i64 %tb)
  %fa = call i64 @rt_load_word(i64 %ba, i64 2)
  %fb = call i64 @rt_load_word(i64 %bb, i64 2)
  %fai = icmp ne i64 %fa, 0
  br i1 %fai, label %erra, label %cfb
erra:
  %ea = call i64 @rt_load_word(i64 %ba, i64 3)
  %r1 = call i64 @rt_mk1(i64 %errtag, i64 %ea)
  ret i64 %r1
cfb:
  %fbi = icmp ne i64 %fb, 0
  br i1 %fbi, label %errb, label %vals
errb:
  %eb = call i64 @rt_load_word(i64 %bb, i64 3)
  %r2 = call i64 @rt_mk1(i64 %errtag, i64 %eb)
  ret i64 %r2
vals:
  %ra = call i64 @rt_load_word(i64 %ba, i64 4)
  %rb = call i64 @rt_load_word(i64 %bb, i64 4)
  %istyped = icmp ne i64 %typed, 0
  br i1 %istyped, label %typedchk, label %plain
plain:
  %pr = call i64 @rt_mk2(i64 %pairtag, i64 %ra, i64 %rb)
  %okr = call i64 @rt_mk1(i64 %oktag, i64 %pr)
  ret i64 %okr
typedchk:
  %etk = add i64 %errtag, 1000000
  %ka = call i64 @rt_kind(i64 %ra)
  %isar = icmp eq i64 %ka, %etk
  br i1 %isar, label %errv, label %kb
errv:
  %ev = call i64 @rt_load_word(i64 %ra, i64 1)
  %er3 = call i64 @rt_mk1(i64 %errtag, i64 %ev)
  ret i64 %er3
kb:
  %kbk = call i64 @rt_kind(i64 %rb)
  %isb = icmp eq i64 %kbk, %etk
  br i1 %isb, label %errv2, label %unwrap
errv2:
  %ev2 = call i64 @rt_load_word(i64 %rb, i64 1)
  %er4 = call i64 @rt_mk1(i64 %errtag, i64 %ev2)
  ret i64 %er4
unwrap:
  %av = call i64 @rt_load_word(i64 %ra, i64 1)
  %bv = call i64 @rt_load_word(i64 %rb, i64 1)
  %pr2 = call i64 @rt_mk2(i64 %pairtag, i64 %av, i64 %bv)
  %okr2 = call i64 @rt_mk1(i64 %oktag, i64 %pr2)
  ret i64 %okr2
}
define i64 @rt_io_par_all(ptr %env) {
entry:
  %acts = call i64 @rt_env(ptr %env, i64 0)
  %oktag = call i64 @rt_env(ptr %env, i64 1)
  %errtag = call i64 @rt_env(ptr %env, i64 2)
  %nilt = call i64 @rt_env(ptr %env, i64 3)
  %cont = call i64 @rt_env(ptr %env, i64 4)
  %n = call i64 @rt_list_count(i64 %acts, i64 %nilt, i64 %cont)
  %arr = call i64 @rt_list_to_array(i64 %acts, i64 %nilt, i64 %cont, i64 %n)
  %r = call i64 @rt_par_join_all(i64 %arr, i64 %n, i64 %oktag, i64 %errtag, i64 %nilt, i64 %cont)
  ret i64 %r
}
define i64 @rt_io_par_map(ptr %env) {
entry:
  %xs = call i64 @rt_env(ptr %env, i64 0)
  %f = call i64 @rt_env(ptr %env, i64 1)
  %oktag = call i64 @rt_env(ptr %env, i64 2)
  %errtag = call i64 @rt_env(ptr %env, i64 3)
  %nilt = call i64 @rt_env(ptr %env, i64 4)
  %cont = call i64 @rt_env(ptr %env, i64 5)
  %n = call i64 @rt_list_count(i64 %xs, i64 %nilt, i64 %cont)
  %arr = call i64 @rt_alloc_array(i64 %n)
  %vals = call i64 @rt_list_to_array(i64 %xs, i64 %nilt, i64 %cont, i64 %n)
  br label %mloop
mloop:
  %i = phi i64 [ 0, %entry ], [ %inext, %mnext ]
  %more = icmp slt i64 %i, %n
  br i1 %more, label %mbody, label %mdone
mbody:
  %x = call i64 @rt_array_get(i64 %vals, i64 %i)
  %th = call i64 @rt_apply1(i64 %f, i64 %x)
  call void @rt_array_set(i64 %arr, i64 %i, i64 %th)
  br label %mnext
mnext:
  %inext = add i64 %i, 1
  br label %mloop
mdone:
  %r = call i64 @rt_par_join_all(i64 %arr, i64 %n, i64 %oktag, i64 %errtag, i64 %nilt, i64 %cont)
  ret i64 %r
}
define i64 @rt_io_race2(ptr %env) {
entry:
  %a = call i64 @rt_env(ptr %env, i64 0)
  %b = call i64 @rt_env(ptr %env, i64 1)
  %oktag = call i64 @rt_env(ptr %env, i64 2)
  %errtag = call i64 @rt_env(ptr %env, i64 3)
  %ta = call i64 @rt_spawn(i64 %a)
  %tb = call i64 @rt_spawn(i64 %b)
  %adp = alloca i64
  store i64 0, ptr %adp
  %bdp = alloca i64
  store i64 0, ptr %bdp
  %lep = alloca i64
  %ew = call i64 @rt_empty_word()
  store i64 %ew, ptr %lep
  br label %loop
loop:
  %da = call i64 @rt_thread_done(i64 %ta)
  %db = call i64 @rt_thread_done(i64 %tb)
  %aisd = icmp ne i64 %da, 0
  br i1 %aisd, label %chka, label %chkdb
chka:
  %ba = call i64 @rt_box_of(i64 %ta)
  %fa = call i64 @rt_load_word(i64 %ba, i64 2)
  %fai = icmp ne i64 %fa, 0
  br i1 %fai, label %afail, label %awin
afail:
  %adf = load i64, ptr %adp
  %seen = icmp ne i64 %adf, 0
  br i1 %seen, label %chkdb, label %amark
amark:
  store i64 1, ptr %adp
  %ea = call i64 @rt_load_word(i64 %ba, i64 3)
  store i64 %ea, ptr %lep
  br label %chkdb
awin:
  call void @rt_thread_cancel(i64 %tb)
  %boxa = call i64 @rt_thread_join(i64 %ta)
  %va = call i64 @rt_load_word(i64 %boxa, i64 4)
  %okr = call i64 @rt_mk1(i64 %oktag, i64 %va)
  ret i64 %okr
chkdb:
  %bisd = icmp ne i64 %db, 0
  br i1 %bisd, label %chkb, label %sleep
chkb:
  %bb = call i64 @rt_box_of(i64 %tb)
  %fb = call i64 @rt_load_word(i64 %bb, i64 2)
  %fbi = icmp ne i64 %fb, 0
  br i1 %fbi, label %bfail, label %bwin
bfail:
  %bdf = load i64, ptr %bdp
  %seenb = icmp ne i64 %bdf, 0
  br i1 %seenb, label %bothdone, label %bmark
bmark:
  store i64 1, ptr %bdp
  %eb = call i64 @rt_load_word(i64 %bb, i64 3)
  store i64 %eb, ptr %lep
  br label %bothdone
bwin:
  call void @rt_thread_cancel(i64 %ta)
  %boxb = call i64 @rt_thread_join(i64 %tb)
  %vb = call i64 @rt_load_word(i64 %boxb, i64 4)
  %okr2 = call i64 @rt_mk1(i64 %oktag, i64 %vb)
  ret i64 %okr2
bothdone:
  %adf2 = load i64, ptr %adp
  %bdf2 = load i64, ptr %bdp
  %adx = icmp ne i64 %adf2, 0
  %bdx = icmp ne i64 %bdf2, 0
  %both = and i1 %adx, %bdx
  br i1 %both, label %allfail, label %sleep
allfail:
  %le = load i64, ptr %lep
  %er = call i64 @rt_mk1(i64 %errtag, i64 %le)
  ret i64 %er
sleep:
  call void @rt_sleep_ms(i64 1)
  br label %loop
}
define i64 @rt_io_race_all(ptr %env) {
entry:
  %acts = call i64 @rt_env(ptr %env, i64 0)
  %oktag = call i64 @rt_env(ptr %env, i64 1)
  %errtag = call i64 @rt_env(ptr %env, i64 2)
  %nilt = call i64 @rt_env(ptr %env, i64 3)
  %cont = call i64 @rt_env(ptr %env, i64 4)
  %n = call i64 @rt_list_count(i64 %acts, i64 %nilt, i64 %cont)
  %is0 = icmp eq i64 %n, 0
  br i1 %is0, label %noact, label %spawnall
noact:
  %nm = call i64 @rt_str_from_cstr(ptr @.noactions_c)
  %ne = call i64 @rt_mk1(i64 %errtag, i64 %nm)
  ret i64 %ne
spawnall:
  %arr = call i64 @rt_list_to_array(i64 %acts, i64 %nilt, i64 %cont, i64 %n)
  %threads = call i64 @rt_alloc_array(i64 %n)
  br label %sloop
sloop:
  %i = phi i64 [ 0, %spawnall ], [ %inext, %snext ]
  %more = icmp slt i64 %i, %n
  br i1 %more, label %sbody, label %poll
sbody:
  %th = call i64 @rt_array_get(i64 %arr, i64 %i)
  %tw = call i64 @rt_spawn(i64 %th)
  call void @rt_array_set(i64 %threads, i64 %i, i64 %tw)
  br label %snext
snext:
  %inext = add i64 %i, 1
  br label %sloop
poll:
  %flags = call i64 @rt_alloc_array(i64 %n)
  %lep = alloca i64
  %ew = call i64 @rt_empty_word()
  store i64 %ew, ptr %lep
  %failp = alloca i64
  store i64 0, ptr %failp
  br label %ploop
ploop:
  %j = phi i64 [ 0, %poll ], [ %jnext, %jnextb ]
  %jmore = icmp slt i64 %j, %n
  br i1 %jmore, label %jbody, label %pend
jbody:
  %tw2 = call i64 @rt_array_get(i64 %threads, i64 %j)
  %d = call i64 @rt_thread_done(i64 %tw2)
  %isd = icmp ne i64 %d, 0
  br i1 %isd, label %jchk, label %jnextb
jchk:
  %box = call i64 @rt_box_of(i64 %tw2)
  %f = call i64 @rt_load_word(i64 %box, i64 2)
  %bad = icmp ne i64 %f, 0
  br i1 %bad, label %jfail, label %jwin
jfail:
  %fl = call i64 @rt_array_get(i64 %flags, i64 %j)
  %seen = icmp ne i64 %fl, 0
  br i1 %seen, label %jnextb, label %jmark
jmark:
  call void @rt_array_set(i64 %flags, i64 %j, i64 1)
  %em = call i64 @rt_load_word(i64 %box, i64 3)
  store i64 %em, ptr %lep
  %fc = load i64, ptr %failp
  %nfc = add i64 %fc, 1
  store i64 %nfc, ptr %failp
  br label %jnextb
jwin:
  call void @rt_cancel_others(i64 %threads, i64 %n, i64 %j)
  %v = call i64 @rt_load_word(i64 %box, i64 4)
  %okr = call i64 @rt_mk1(i64 %oktag, i64 %v)
  ret i64 %okr
jnextb:
  %jnext = add i64 %j, 1
  br label %ploop
pend:
  %fc2 = load i64, ptr %failp
  %allf = icmp sge i64 %fc2, %n
  br i1 %allf, label %allfailed, label %psleep
allfailed:
  %le = load i64, ptr %lep
  %er = call i64 @rt_mk1(i64 %errtag, i64 %le)
  ret i64 %er
psleep:
  call void @rt_sleep_ms(i64 1)
  br label %ploop
}
define void @rt_cancel_others(i64 %threads, i64 %n, i64 %winner) {
entry:
  br label %loop
loop:
  %i = phi i64 [ 0, %entry ], [ %inext, %next ]
  %more = icmp slt i64 %i, %n
  br i1 %more, label %body, label %done
body:
  %skip = icmp eq i64 %i, %winner
  br i1 %skip, label %next, label %cancel
cancel:
  %tw = call i64 @rt_array_get(i64 %threads, i64 %i)
  call void @rt_thread_cancel(i64 %tw)
  br label %next
next:
  %inext = add i64 %i, 1
  br label %loop
done:
  ret void
}

; ---------- streams ----------
define i64 @rt_stream_entry(i64 %id) {
entry:
  %off = mul i64 %id, 48
  %base = ptrtoint ptr @rt_streams to i64
  %addr = add i64 %base, %off
  ret i64 %addr
}
define i64 @rt_stream_new(i64 %kind, i64 %handle) {
entry:
  %id = load i64, ptr @rt_stream_next
  %nid = add i64 %id, 1
  store i64 %nid, ptr @rt_stream_next
  %ea = call i64 @rt_stream_entry(i64 %id)
  %ep = inttoptr i64 %ea to ptr
  store i64 1, ptr %ep
  %p1 = getelementptr i8, ptr %ep, i64 8
  store i64 %kind, ptr %p1
  %p2 = getelementptr i8, ptr %ep, i64 16
  store i64 %handle, ptr %p2
  %p3 = getelementptr i8, ptr %ep, i64 24
  store i64 0, ptr %p3
  %p4 = getelementptr i8, ptr %ep, i64 32
  store i64 0, ptr %p4
  %p5 = getelementptr i8, ptr %ep, i64 40
  store i64 0, ptr %p5
  ret i64 %id
}
define ptr @rt_stream_slot(i64 %id, i64 %off) {
entry:
  %ea = call i64 @rt_stream_entry(i64 %id)
  %addr = add i64 %ea, %off
  %p = inttoptr i64 %addr to ptr
  ret ptr %p
}
define i64 @rt_stream_kind(i64 %id) {
entry:
  %p = call ptr @rt_stream_slot(i64 %id, i64 8)
  %r = load i64, ptr %p
  ret i64 %r
}
define i64 @rt_stream_handle(i64 %id) {
entry:
  %p = call ptr @rt_stream_slot(i64 %id, i64 16)
  %r = load i64, ptr %p
  ret i64 %r
}
define void @rt_close_stream_id(i64 %id) {
entry:
  %p = call ptr @rt_stream_slot(i64 %id, i64 0)
  %open = load i64, ptr %p
  %isopen = icmp ne i64 %open, 0
  br i1 %isopen, label %go, label %ret
go:
  store i64 0, ptr %p
  %kind = call i64 @rt_stream_kind(i64 %id)
  %h = call i64 @rt_stream_handle(i64 %id)
  %isnet = icmp eq i64 %kind, 3
  br i1 %isnet, label %net, label %file
file:
  %isstdin = icmp eq i64 %kind, 4
  br i1 %isstdin, label %ret, label %closefd
closefd:
  %c = call i32 @close(i64 %h)
  br label %ret
net:
  %sd = call i32 @shutdown(i64 %h, i32 2)
  %c2 = call i32 @close(i64 %h)
  br label %ret
ret:
  ret void
}
define void @rt_close_stream_word(i64 %stream) {
entry:
  %id = call i64 @rt_load_word(i64 %stream, i64 1)
  call void @rt_close_stream_id(i64 %id)
  ret void
}
define i64 @rt_io_open_read(ptr %env) {
entry:
  %path = call i64 @rt_env(ptr %env, i64 0)
  %oktag = call i64 @rt_env(ptr %env, i64 1)
  %errtag = call i64 @rt_env(ptr %env, i64 2)
  %sttag = call i64 @rt_env(ptr %env, i64 3)
  %fd = call i64 @rt_open_read(i64 %path)
  %bad = icmp slt i64 %fd, 0
  br i1 %bad, label %fail, label %ok
fail:
  %emsg = call i64 @rt_errno_str()
  %err = call i64 @rt_mk1(i64 %errtag, i64 %emsg)
  ret i64 %err
ok:
  %id = call i64 @rt_stream_new(i64 1, i64 %fd)
  %sw = call i64 @rt_mk1(i64 %sttag, i64 %id)
  %res = call i64 @rt_mk1(i64 %oktag, i64 %sw)
  ret i64 %res
}
define i64 @rt_io_open_write(ptr %env) {
entry:
  %path = call i64 @rt_env(ptr %env, i64 0)
  %oktag = call i64 @rt_env(ptr %env, i64 1)
  %errtag = call i64 @rt_env(ptr %env, i64 2)
  %sttag = call i64 @rt_env(ptr %env, i64 3)
  %fd = call i64 @rt_open_write(i64 %path)
  %bad = icmp slt i64 %fd, 0
  br i1 %bad, label %fail, label %ok
fail:
  %emsg = call i64 @rt_errno_str()
  %err = call i64 @rt_mk1(i64 %errtag, i64 %emsg)
  ret i64 %err
ok:
  %id = call i64 @rt_stream_new(i64 2, i64 %fd)
  %sw = call i64 @rt_mk1(i64 %sttag, i64 %id)
  %res = call i64 @rt_mk1(i64 %oktag, i64 %sw)
  ret i64 %res
}
define i64 @rt_io_open_stdin(ptr %env) {
entry:
  %oktag = call i64 @rt_env(ptr %env, i64 0)
  %errtag = call i64 @rt_env(ptr %env, i64 1)
  %sttag = call i64 @rt_env(ptr %env, i64 2)
  %id = call i64 @rt_stream_new(i64 4, i64 0)
  %sw = call i64 @rt_mk1(i64 %sttag, i64 %id)
  %res = call i64 @rt_mk1(i64 %oktag, i64 %sw)
  ret i64 %res
}
define i64 @rt_io_read_chunk(ptr %env) {
entry:
  %stream = call i64 @rt_env(ptr %env, i64 0)
  %maxw = call i64 @rt_env(ptr %env, i64 1)
  %oktag = call i64 @rt_env(ptr %env, i64 2)
  %errtag = call i64 @rt_env(ptr %env, i64 3)
  %chtag = call i64 @rt_env(ptr %env, i64 4)
  %id = call i64 @rt_load_word(i64 %stream, i64 1)
  %openp = call ptr @rt_stream_slot(i64 %id, i64 0)
  %open = load i64, ptr %openp
  %isopen = icmp ne i64 %open, 0
  br i1 %isopen, label %go, label %fail
fail:
  %m = call i64 @rt_str_from_cstr(ptr @.notreadable_c)
  %er = call i64 @rt_mk1(i64 %errtag, i64 %m)
  ret i64 %er
go:
  %max = call i64 @rt_unbox(i64 %maxw)
  %pos = icmp sgt i64 %max, 0
  br i1 %pos, label %doread, label %empty
empty:
  %ch0 = call i64 @rt_mk2(i64 %chtag, i64 0, i64 4)
  %ok0 = call i64 @rt_mk1(i64 %oktag, i64 %ch0)
  ret i64 %ok0
doread:
  %cap = icmp sgt i64 %max, 1048576
  %size = select i1 %cap, i64 1048576, i64 %max
  %buf = call ptr @malloc(i64 %size)
  %kind = call i64 @rt_stream_kind(i64 %id)
  %isd = icmp eq i64 %kind, 4
  br i1 %isd, label %stdin, label %normal
stdin:
  %in = load ptr, ptr @stdin
  %got0 = call i64 @fread(ptr %buf, i64 1, i64 %size, ptr %in)
  br label %after
normal:
  %h = call i64 @rt_stream_handle(i64 %id)
  %got1 = call i64 @read(i64 %h, ptr %buf, i64 %size)
  br label %after
after:
  %got = phi i64 [ %got0, %stdin ], [ %got1, %normal ]
  %bad = icmp slt i64 %got, 0
  br i1 %bad, label %readfail, label %ok
readfail:
  %em = call i64 @rt_errno_str()
  %er2 = call i64 @rt_mk1(i64 %errtag, i64 %em)
  ret i64 %er2
ok:
  %data = call i64 @rt_str_from_buf(ptr %buf, i64 %got)
  %eof = icmp eq i64 %got, 0
  %eofw = select i1 %eof, i64 5, i64 4
  %ch = call i64 @rt_mk2(i64 %chtag, i64 %data, i64 %eofw)
  %okr = call i64 @rt_mk1(i64 %oktag, i64 %ch)
  ret i64 %okr
}
define i64 @rt_io_write_chunk(ptr %env) {
entry:
  %stream = call i64 @rt_env(ptr %env, i64 0)
  %text = call i64 @rt_env(ptr %env, i64 1)
  %oktag = call i64 @rt_env(ptr %env, i64 2)
  %errtag = call i64 @rt_env(ptr %env, i64 3)
  %id = call i64 @rt_load_word(i64 %stream, i64 1)
  %openp = call ptr @rt_stream_slot(i64 %id, i64 0)
  %open = load i64, ptr %openp
  %isopen = icmp ne i64 %open, 0
  br i1 %isopen, label %go, label %fail
fail:
  %m = call i64 @rt_str_from_cstr(ptr @.notwritable_c)
  %er = call i64 @rt_mk1(i64 %errtag, i64 %m)
  ret i64 %er
go:
  %h = call i64 @rt_stream_handle(i64 %id)
  %w = call i64 @rt_write_all_fd(i64 %h, i64 %text)
  %bad = icmp eq i64 %w, 0
  br i1 %bad, label %wf, label %ok
wf:
  %em = call i64 @rt_errno_str()
  %er2 = call i64 @rt_mk1(i64 %errtag, i64 %em)
  ret i64 %er2
ok:
  %okr = call i64 @rt_mk1(i64 %oktag, i64 6)
  ret i64 %okr
}
define i64 @rt_io_close_stream(ptr %env) {
entry:
  %stream = call i64 @rt_env(ptr %env, i64 0)
  call void @rt_close_stream_word(i64 %stream)
  ret i64 6
}

; ---------- networking ----------
define i64 @rt_sock_addr(ptr %hostp, i64 %port) {
entry:
  %sa = call ptr @calloc(i64 1, i64 16)
  %fam = getelementptr i8, ptr %sa, i64 0
  store i16 2, ptr %fam
  %pp = getelementptr i8, ptr %sa, i64 2
  %p16 = trunc i64 %port to i16
  %be = call i16 @llvm.bswap.i16(i16 %p16)
  store i16 %be, ptr %pp
  %ip = getelementptr i8, ptr %sa, i64 4
  %ok = call i32 @inet_pton(i32 2, ptr %hostp, ptr %ip)
  %out = ptrtoint ptr %sa to i64
  ret i64 %out
}
declare i16 @llvm.bswap.i16(i16)
declare i32 @inet_pton(i32, ptr, ptr)
declare i64 @htonl(i64)
declare i64 @ntohl(i64)
declare i64 @htons(i64)
declare i64 @ntohs(i64)
define i64 @rt_tcp_connect(i64 %hostw, i64 %portw) {
entry:
  %host = call ptr @rt_str_data(i64 %hostw)
  %port = call i64 @rt_unbox(i64 %portw)
  %fd = call i32 @socket(i32 2, i32 1, i32 0)
  %fdok = icmp sge i32 %fd, 0
  br i1 %fdok, label %go, label %fail
go:
  %saw = call i64 @rt_sock_addr(ptr %host, i64 %port)
  %sa = inttoptr i64 %saw to ptr
  %r = call i32 @connect(i32 %fd, ptr %sa, i32 16)
  %cok = icmp eq i32 %r, 0
  br i1 %cok, label %ok, label %cfail
ok:
  %fdw = sext i32 %fd to i64
  ret i64 %fdw
cfail:
  %c = call i32 @close(i32 %fd)
  %em = call i64 @rt_str_from_cstr(ptr @.conn_msg)
  store i64 %em, ptr @.rt_net_err
  br label %fail
fail:
  store i64 1, ptr @.io_failed
  %m = load i64, ptr @.rt_net_err
  store i64 %m, ptr @.io_err
  ret i64 6
}
define i64 @rt_tcp_listen(i64 %hostw, i64 %portw) {
entry:
  %host = call ptr @rt_str_data(i64 %hostw)
  %port = call i64 @rt_unbox(i64 %portw)
  %fd = call i32 @socket(i32 2, i32 1, i32 0)
  %fdok = icmp sge i32 %fd, 0
  br i1 %fdok, label %go, label %fail
go:
  %one = alloca i32
  store i32 1, ptr %one
  %so = call i32 @setsockopt(i32 %fd, i32 1, i32 2, ptr %one, i32 4)
  %saw = call i64 @rt_sock_addr(ptr %host, i64 %port)
  %sa = inttoptr i64 %saw to ptr
  %r = call i32 @bind(i32 %fd, ptr %sa, i32 16)
  %bok = icmp eq i32 %r, 0
  br i1 %bok, label %bindok, label %bfail
bindok:
  %l = call i32 @listen(i32 %fd, i32 16)
  %lok = icmp eq i32 %l, 0
  br i1 %lok, label %ok, label %lfail
ok:
  %fdw = sext i32 %fd to i64
  ret i64 %fdw
bfail:
  %c1 = call i32 @close(i32 %fd)
  %em1 = call i64 @rt_str_from_cstr(ptr @.bind_msg)
  store i64 %em1, ptr @.rt_net_err
  br label %fail
lfail:
  %c2 = call i32 @close(i32 %fd)
  %em2 = call i64 @rt_str_from_cstr(ptr @.listen_msg)
  store i64 %em2, ptr @.rt_net_err
  br label %fail
fail:
  store i64 1, ptr @.io_failed
  %m = load i64, ptr @.rt_net_err
  store i64 %m, ptr @.io_err
  ret i64 6
}
define i64 @rt_tcp_accept(i64 %fdw) {
entry:
  %fd = trunc i64 %fdw to i32
  %cfd = call i32 @accept(i32 %fd, ptr null, ptr null)
  %ok = icmp sge i32 %cfd, 0
  br i1 %ok, label %yes, label %fail
yes:
  %cw = sext i32 %cfd to i64
  ret i64 %cw
fail:
  store i64 1, ptr @.io_failed
  %m = call i64 @rt_str_from_cstr(ptr @.accept_msg)
  store i64 %m, ptr @.io_err
  ret i64 6
}
define i64 @rt_tcp_port(i64 %fdw) {
entry:
  %fd = trunc i64 %fdw to i32
  %sa = call ptr @calloc(i64 1, i64 16)
  %lenp = alloca i32
  store i32 16, ptr %lenp
  %r = call i32 @getsockname(i32 %fd, ptr %sa, ptr %lenp)
  %ok = icmp eq i32 %r, 0
  br i1 %ok, label %yes, label %fail
yes:
  %pp = getelementptr i8, ptr %sa, i64 2
  %p16 = load i16, ptr %pp
  %port = call i16 @llvm.bswap.i16(i16 %p16)
  %pw = zext i16 %port to i64
  %word = call i64 @rt_tag_int(i64 %pw)
  ret i64 %word
fail:
  %z = call i64 @rt_tag_int(i64 0)
  ret i64 %z
}
define i64 @rt_poll_fd(i64 %fdw, i64 %ms) {
entry:
  %fd = trunc i64 %fdw to i32
  %fd64 = sext i32 %fd to i64
  %pfd = alloca [2 x i64]
  %p0 = getelementptr [2 x i64], ptr %pfd, i64 0, i64 0
  store i64 %fd64, ptr %p0
  %p1 = getelementptr [2 x i64], ptr %pfd, i64 0, i64 1
  store i64 1, ptr %p1
  %ms32 = trunc i64 %ms to i32
  %r = call i32 @poll(ptr %pfd, i64 1, i32 %ms32)
  %rz = icmp sgt i32 %r, 0
  %rw = select i1 %rz, i64 5, i64 4
  ret i64 %rw
}
define i64 @rt_io_open_tcp(ptr %env) {
entry:
  %host = call i64 @rt_env(ptr %env, i64 0)
  %port = call i64 @rt_env(ptr %env, i64 1)
  %oktag = call i64 @rt_env(ptr %env, i64 2)
  %errtag = call i64 @rt_env(ptr %env, i64 3)
  %sttag = call i64 @rt_env(ptr %env, i64 4)
  store i64 0, ptr @.io_failed
  %fd = call i64 @rt_tcp_connect(i64 %host, i64 %port)
  %f = load i64, ptr @.io_failed
  %bad = icmp ne i64 %f, 0
  br i1 %bad, label %fail, label %ok
fail:
  %em = load i64, ptr @.io_err
  %er = call i64 @rt_mk1(i64 %errtag, i64 %em)
  store i64 0, ptr @.io_failed
  ret i64 %er
ok:
  %id = call i64 @rt_stream_new(i64 3, i64 %fd)
  %sw = call i64 @rt_mk1(i64 %sttag, i64 %id)
  %res = call i64 @rt_mk1(i64 %oktag, i64 %sw)
  ret i64 %res
}
define i64 @rt_io_open_tcp_timeout(ptr %env) {
entry:
  %r = call i64 @rt_io_open_tcp(ptr %env)
  ret i64 %r
}
define i64 @rt_io_open_tls(ptr %env) {
entry:
  %host = call i64 @rt_env(ptr %env, i64 0)
  %port = call i64 @rt_env(ptr %env, i64 1)
  %ca = call i64 @rt_env(ptr %env, i64 2)
  %oktag = call i64 @rt_env(ptr %env, i64 3)
  %errtag = call i64 @rt_env(ptr %env, i64 4)
  %sttag = call i64 @rt_env(ptr %env, i64 5)
  store i64 0, ptr @.io_failed
  %fd = call i64 @rt_tcp_connect(i64 %host, i64 %port)
  %f = load i64, ptr @.io_failed
  %bad = icmp ne i64 %f, 0
  br i1 %bad, label %fail, label %handshake
fail:
  %em0 = load i64, ptr @.io_err
  %er0 = call i64 @rt_mk1(i64 %errtag, i64 %em0)
  store i64 0, ptr @.io_failed
  ret i64 %er0
handshake:
  %sslfd = call i64 @rt_tls_client(i64 %fd, i64 %host, i64 %ca)
  %hf = load i64, ptr @.io_failed
  %hbad = icmp ne i64 %hf, 0
  br i1 %hbad, label %hfail, label %ok
hfail:
  %em = load i64, ptr @.io_err
  %er = call i64 @rt_mk1(i64 %errtag, i64 %em)
  store i64 0, ptr @.io_failed
  ret i64 %er
ok:
  %id = call i64 @rt_stream_new(i64 3, i64 %fd)
  %sslslot = call ptr @rt_stream_slot(i64 %id, i64 24)
  store i64 %sslfd, ptr %sslslot
  %sw = call i64 @rt_mk1(i64 %sttag, i64 %id)
  %res = call i64 @rt_mk1(i64 %oktag, i64 %sw)
  ret i64 %res
}
define i64 @rt_io_open_tls_timeout(ptr %env) {
entry:
  %r = call i64 @rt_io_open_tls(ptr %env)
  ret i64 %r
}
define i64 @rt_tls_client(i64 %fd, i64 %host, i64 %ca) {
entry:
  %method = call ptr @TLS_client_method()
  %ctx = call ptr @SSL_CTX_new(ptr %method)
  %ssl = call ptr @SSL_new(ptr %ctx)
  %fd32 = trunc i64 %fd to i32
  %sfd = call i32 @SSL_set_fd(ptr %ssl, i32 %fd32)
  %r = call i32 @SSL_connect(ptr %ssl)
  %ok = icmp eq i32 %r, 1
  br i1 %ok, label %yes, label %fail
yes:
  %w = ptrtoint ptr %ssl to i64
  ret i64 %w
fail:
  store i64 1, ptr @.io_failed
  %m = call i64 @rt_str_from_cstr(ptr @.tlsfail_c)
  store i64 %m, ptr @.io_err
  ret i64 0
}

define i64 @rt_io_listen_tcp(ptr %env) {
entry:
  %host = call i64 @rt_env(ptr %env, i64 0)
  %port = call i64 @rt_env(ptr %env, i64 1)
  %oktag = call i64 @rt_env(ptr %env, i64 2)
  %errtag = call i64 @rt_env(ptr %env, i64 3)
  %svtag = call i64 @rt_env(ptr %env, i64 4)
  store i64 0, ptr @.io_failed
  %fd = call i64 @rt_tcp_listen(i64 %host, i64 %port)
  %f = load i64, ptr @.io_failed
  %bad = icmp ne i64 %f, 0
  br i1 %bad, label %fail, label %ok
fail:
  %em = load i64, ptr @.io_err
  %er = call i64 @rt_mk1(i64 %errtag, i64 %em)
  store i64 0, ptr @.io_failed
  ret i64 %er
ok:
  %sid = call i64 @rt_server_new(i64 %fd)
  %sw = call i64 @rt_mk1(i64 %svtag, i64 %sid)
  %res = call i64 @rt_mk1(i64 %oktag, i64 %sw)
  ret i64 %res
}
define i64 @rt_io_listen_tls(ptr %env) {
entry:
  %host = call i64 @rt_env(ptr %env, i64 0)
  %port = call i64 @rt_env(ptr %env, i64 1)
  %cert = call i64 @rt_env(ptr %env, i64 2)
  %key = call i64 @rt_env(ptr %env, i64 3)
  %oktag = call i64 @rt_env(ptr %env, i64 4)
  %errtag = call i64 @rt_env(ptr %env, i64 5)
  %svtag = call i64 @rt_env(ptr %env, i64 6)
  store i64 0, ptr @.io_failed
  %fd = call i64 @rt_tcp_listen(i64 %host, i64 %port)
  %f = load i64, ptr @.io_failed
  %bad = icmp ne i64 %f, 0
  br i1 %bad, label %fail, label %ok
fail:
  %em = load i64, ptr @.io_err
  %er = call i64 @rt_mk1(i64 %errtag, i64 %em)
  store i64 0, ptr @.io_failed
  ret i64 %er
ok:
  %sid = call i64 @rt_server_new(i64 %fd)
  %ctx = call i64 @rt_tls_server_ctx(i64 %cert, i64 %key)
  %ctxslot = call ptr @rt_server_slot(i64 %sid, i64 16)
  store i64 %ctx, ptr %ctxslot
  %sw = call i64 @rt_mk1(i64 %svtag, i64 %sid)
  %res = call i64 @rt_mk1(i64 %oktag, i64 %sw)
  ret i64 %res
}
define i64 @rt_server_new(i64 %fd) {
entry:
  %idx = load i64, ptr @rt_server_next
  %nidx = add i64 %idx, 1
  store i64 %nidx, ptr @rt_server_next
  %off = mul i64 %idx, 48
  %base = ptrtoint ptr @rt_servers to i64
  %addr = add i64 %base, %off
  %p = inttoptr i64 %addr to ptr
  store i64 1, ptr %p
  %p1 = getelementptr i8, ptr %p, i64 8
  store i64 %fd, ptr %p1
  %p2 = getelementptr i8, ptr %p, i64 16
  store i64 0, ptr %p2
  ret i64 %idx
}
define ptr @rt_server_slot(i64 %id, i64 %off) {
entry:
  %o = mul i64 %id, 48
  %base = ptrtoint ptr @rt_servers to i64
  %addr = add i64 %base, %o
  %addr2 = add i64 %addr, %off
  %p = inttoptr i64 %addr2 to ptr
  ret ptr %p
}
define i64 @rt_tls_server_ctx(i64 %certw, i64 %keyw) {
entry:
  %method = call ptr @TLS_server_method()
  %ctx = call ptr @SSL_CTX_new(ptr %method)
  %certp = call ptr @rt_str_data(i64 %certw)
  %keyp = call ptr @rt_str_data(i64 %keyw)
  %c = call i32 @SSL_CTX_use_certificate_file(ptr %ctx, ptr %certp, i32 1)
  %k = call i32 @SSL_CTX_use_PrivateKey_file(ptr %ctx, ptr %keyp, i32 1)
  %w = ptrtoint ptr %ctx to i64
  ret i64 %w
}
define i64 @rt_io_accept_tcp(ptr %env) {
entry:
  %server = call i64 @rt_env(ptr %env, i64 0)
  %oktag = call i64 @rt_env(ptr %env, i64 1)
  %errtag = call i64 @rt_env(ptr %env, i64 2)
  %sttag = call i64 @rt_env(ptr %env, i64 3)
  %sid = call i64 @rt_load_word(i64 %server, i64 1)
  %openp = call ptr @rt_server_slot(i64 %sid, i64 0)
  %open = load i64, ptr %openp
  %isopen = icmp ne i64 %open, 0
  br i1 %isopen, label %go, label %fail
fail:
  %m = call i64 @rt_str_from_cstr(ptr @.notlisten_c)
  %er = call i64 @rt_mk1(i64 %errtag, i64 %m)
  ret i64 %er
go:
  %fdp = call ptr @rt_server_slot(i64 %sid, i64 8)
  %fd = load i64, ptr %fdp
  store i64 0, ptr @.io_failed
  %cfd = call i64 @rt_tcp_accept(i64 %fd)
  %f = load i64, ptr @.io_failed
  %bad = icmp ne i64 %f, 0
  br i1 %bad, label %afail, label %ok
afail:
  %em = load i64, ptr @.io_err
  %er2 = call i64 @rt_mk1(i64 %errtag, i64 %em)
  store i64 0, ptr @.io_failed
  ret i64 %er2
ok:
  %id = call i64 @rt_stream_new(i64 3, i64 %cfd)
  %sw = call i64 @rt_mk1(i64 %sttag, i64 %id)
  %res = call i64 @rt_mk1(i64 %oktag, i64 %sw)
  ret i64 %res
}
define i64 @rt_io_accept_tcp_timeout(ptr %env) {
entry:
  %server = call i64 @rt_env(ptr %env, i64 0)
  %ms = call i64 @rt_env(ptr %env, i64 1)
  %oktag = call i64 @rt_env(ptr %env, i64 2)
  %errtag = call i64 @rt_env(ptr %env, i64 3)
  %sttag = call i64 @rt_env(ptr %env, i64 4)
  %sid = call i64 @rt_load_word(i64 %server, i64 1)
  %openp = call ptr @rt_server_slot(i64 %sid, i64 0)
  %open = load i64, ptr %openp
  %isopen = icmp ne i64 %open, 0
  br i1 %isopen, label %go, label %fail
fail:
  %m = call i64 @rt_str_from_cstr(ptr @.notlisten_c)
  %er = call i64 @rt_mk1(i64 %errtag, i64 %m)
  ret i64 %er
go:
  %fdp = call ptr @rt_server_slot(i64 %sid, i64 8)
  %fd = load i64, ptr %fdp
  %msv = call i64 @rt_unbox(i64 %ms)
  %ready = call i64 @rt_poll_fd(i64 %fd, i64 %msv)
  %isy = icmp eq i64 %ready, 5
  br i1 %isy, label %accept, label %timeout
timeout:
  %tm = call i64 @rt_str_from_cstr(ptr @.timeout_c)
  %ter = call i64 @rt_mk1(i64 %errtag, i64 %tm)
  ret i64 %ter
accept:
  store i64 0, ptr @.io_failed
  %cfd = call i64 @rt_tcp_accept(i64 %fd)
  %f = load i64, ptr @.io_failed
  %bad = icmp ne i64 %f, 0
  br i1 %bad, label %afail, label %ok
afail:
  %em = load i64, ptr @.io_err
  %er2 = call i64 @rt_mk1(i64 %errtag, i64 %em)
  store i64 0, ptr @.io_failed
  ret i64 %er2
ok:
  %id = call i64 @rt_stream_new(i64 3, i64 %cfd)
  %sw = call i64 @rt_mk1(i64 %sttag, i64 %id)
  %res = call i64 @rt_mk1(i64 %oktag, i64 %sw)
  ret i64 %res
}
define i64 @rt_io_accept_tcp_many(ptr %env) {
entry:
  %server = call i64 @rt_env(ptr %env, i64 0)
  %count = call i64 @rt_env(ptr %env, i64 1)
  %oktag = call i64 @rt_env(ptr %env, i64 2)
  %errtag = call i64 @rt_env(ptr %env, i64 3)
  %sttag = call i64 @rt_env(ptr %env, i64 4)
  %niltag = call i64 @rt_env(ptr %env, i64 5)
  %constag = call i64 @rt_env(ptr %env, i64 6)
  %sid = call i64 @rt_load_word(i64 %server, i64 1)
  %fdp = call ptr @rt_server_slot(i64 %sid, i64 8)
  %fd = load i64, ptr %fdp
  %n = call i64 @rt_unbox(i64 %count)
  %arr = call i64 @rt_alloc_array(i64 %n)
  br label %loop
loop:
  %i = phi i64 [ 0, %entry ], [ %inext, %next ]
  %more = icmp slt i64 %i, %n
  br i1 %more, label %body, label %done
body:
  %cfd = call i64 @rt_tcp_accept(i64 %fd)
  %id = call i64 @rt_stream_new(i64 3, i64 %cfd)
  %sw = call i64 @rt_mk1(i64 %sttag, i64 %id)
  call void @rt_array_set(i64 %arr, i64 %i, i64 %sw)
  br label %next
next:
  %inext = add i64 %i, 1
  br label %loop
done:
  %lst = call i64 @rt_list_from_array(i64 %arr, i64 %niltag, i64 %constag)
  %ok = call i64 @rt_mk1(i64 %oktag, i64 %lst)
  ret i64 %ok
}
define i64 @rt_io_local_port(ptr %env) {
entry:
  %server = call i64 @rt_env(ptr %env, i64 0)
  %oktag = call i64 @rt_env(ptr %env, i64 1)
  %errtag = call i64 @rt_env(ptr %env, i64 2)
  %sid = call i64 @rt_load_word(i64 %server, i64 1)
  %openp = call ptr @rt_server_slot(i64 %sid, i64 0)
  %open = load i64, ptr %openp
  %isopen = icmp ne i64 %open, 0
  br i1 %isopen, label %go, label %fail
fail:
  %m = call i64 @rt_str_from_cstr(ptr @.notlisten_c)
  %er = call i64 @rt_mk1(i64 %errtag, i64 %m)
  ret i64 %er
go:
  %fdp = call ptr @rt_server_slot(i64 %sid, i64 8)
  %fd = load i64, ptr %fdp
  %port = call i64 @rt_tcp_port(i64 %fd)
  %ok = call i64 @rt_mk1(i64 %oktag, i64 %port)
  ret i64 %ok
}
define i64 @rt_io_close_server(ptr %env) {
entry:
  %server = call i64 @rt_env(ptr %env, i64 0)
  %sid = call i64 @rt_load_word(i64 %server, i64 1)
  %openp = call ptr @rt_server_slot(i64 %sid, i64 0)
  %open = load i64, ptr %openp
  %isopen = icmp ne i64 %open, 0
  br i1 %isopen, label %go, label %ret
go:
  store i64 0, ptr %openp
  %fdp = call ptr @rt_server_slot(i64 %sid, i64 8)
  %fd = load i64, ptr %fdp
  %fd32 = trunc i64 %fd to i32
  %c = call i32 @close(i32 %fd32)
  br label %ret
ret:
  ret i64 6
}
define i64 @rt_io_bad(ptr %env) {
entry:
  %m = call i64 @rt_str_from_cstr(ptr @.netfail_c)
  %r = call i64 @rt_io_mark_fail(i64 %m)
  ret i64 %r
}
"#;
