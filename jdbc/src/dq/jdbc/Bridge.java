package dq.jdbc;

import java.io.*;
import java.math.BigDecimal;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.charset.Charset;
import java.nio.charset.StandardCharsets;
import java.sql.*;
import java.util.*;

/**
 * JDBC로 DB를 읽어 표준출력에 CSV로 내보내는 연결 모듈. 조회만 수행한다.
 * 요청은 표준입력으로 "키=값" 줄 단위로 받는다(비밀번호가 실행 인자에 노출되지 않게 하기 위함).
 * 요청의 끝은 "." 줄이다. 그 뒤 표준입력이 닫히면(중지 또는 화면 종료) DB에서 실행 중인 쿼리를 취소하고 끝낸다.
 * 표준오류의 "NOTE:"는 참고 사항, "ERROR:"는 실패 원인이다.
 */
public final class Bridge {
    private static final int TEXT_LIMIT = 4000;
    private static final Set<String> SYSTEM = new HashSet<>(Arrays.asList(
        "PG_CATALOG", "INFORMATION_SCHEMA", "PG_TOAST", "SYS", "SYSTEM", "SYSCAT", "SYSGIS", "MYSQL", "PERFORMANCE_SCHEMA"));

    /** 취소할 수 있도록 기억하는 현재 쿼리 */
    private static volatile Statement running;

    public static void main(String[] args) {
        PrintStream err = utf8(System.err);
        try {
            Map<String, String> q = new HashMap<>();
            BufferedReader in = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
            for (String l; (l = in.readLine()) != null && !l.equals("."); ) {
                int i = l.indexOf('=');
                if (i > 0) q.put(l.substring(0, i), l.substring(i + 1));
            }
            watch(in);
            try (Connection c = connect(q);
                 Writer out = new BufferedWriter(new OutputStreamWriter(new FileOutputStream(FileDescriptor.out), StandardCharsets.UTF_8), 1 << 16)) {
                String cmd = get(q, "cmd");
                if (cmd.equals("test")) test(c, out);
                else if (cmd.equals("tables")) tables(c, q, out, err);
                else if (cmd.equals("rows")) rows(c, q, out, err);
                else throw new IllegalArgumentException("알 수 없는 명령: " + cmd);
            }
        } catch (Throwable e) {
            err.println("ERROR:" + message(e));
            err.flush();
            Runtime.getRuntime().halt(2);
        }
        err.flush();
        Runtime.getRuntime().halt(0);
    }

    /** 표준입력이 닫히면 서버의 쿼리까지 취소한다. 취소가 늦어져도 4초 뒤에는 끝낸다. */
    private static void watch(BufferedReader in) {
        Thread t = new Thread(() -> {
            try { while (in.readLine() != null) { /* 닫힐 때까지 기다린다 */ } } catch (IOException ignore) { /* 닫힌 것으로 본다 */ }
            Thread limit = new Thread(() -> {
                try { Thread.sleep(4000); } catch (InterruptedException ignore) { /* 바로 끝낸다 */ }
                Runtime.getRuntime().halt(3);
            });
            limit.setDaemon(true);
            limit.start();
            Statement s = running;
            if (s != null) try { s.cancel(); } catch (SQLException ignore) { /* 이미 끝난 쿼리 */ }
            Runtime.getRuntime().halt(3);
        });
        t.setDaemon(true);
        t.start();
    }

    private static PrintStream utf8(OutputStream o) {
        try { return new PrintStream(o, true, "UTF-8"); } catch (UnsupportedEncodingException e) { throw new IllegalStateException(e); }
    }

    private static String get(Map<String, String> q, String k) { return q.getOrDefault(k, ""); }

    private static String message(Throwable e) {
        String m = e.getMessage();
        StringBuilder s = new StringBuilder(m == null ? e.getClass().getName() : m);
        Throwable c = e.getCause();
        if (c != null && c.getMessage() != null && !s.toString().contains(c.getMessage())) s.append(" (").append(c.getMessage()).append(")");
        return s.toString().replaceAll("\\s*[\\r\\n]+\\s*", " ");
    }

    /** ${이름} 형식이면 환경변수에서 읽는다 */
    private static String env(String v) {
        if (!v.startsWith("${") || !v.endsWith("}")) return v;
        String n = v.substring(2, v.length() - 1), e = System.getenv(n);
        if (e == null) throw new IllegalArgumentException("환경변수 " + n + "이(가) 설정되어 있지 않습니다.");
        return e;
    }

    static Connection connect(Map<String, String> q) throws Exception {
        String url = get(q, "url").trim(), pick = get(q, "jar"), cls = get(q, "class").trim();
        File[] jars = new File(get(q, "drivers")).listFiles((d, n) -> n.toLowerCase(Locale.ROOT).endsWith(".jar"));
        if (jars == null || jars.length == 0) throw new IllegalStateException("drivers 폴더에 JDBC 파일(.jar)이 없습니다.");
        // 같은 클래스를 가진 드라이버(Tibero 5와 7 등)가 있어도 지정한 파일이 먼저 쓰이도록 맨 앞에 둔다
        Arrays.sort(jars, Comparator.comparing((File f) -> !f.getName().equals(pick)).thenComparing(File::getName, Comparator.reverseOrder()));
        if (!pick.isEmpty() && !jars[0].getName().equals(pick)) throw new IllegalStateException("drivers 폴더에 " + pick + " 파일이 없습니다.");
        URL[] urls = new URL[jars.length];
        for (int i = 0; i < jars.length; i++) urls[i] = jars[i].toURI().toURL();
        URLClassLoader loader = new URLClassLoader(urls, Bridge.class.getClassLoader());
        Thread.currentThread().setContextClassLoader(loader);

        Driver driver = null;
        if (!cls.isEmpty()) {
            driver = (Driver) Class.forName(cls, true, loader).getDeclaredConstructor().newInstance();
            if (!driver.acceptsURL(url)) driver = null;
        } else {
            Iterator<Driver> it = ServiceLoader.load(Driver.class, loader).iterator();
            while (driver == null) {
                try {
                    if (!it.hasNext()) break;
                    Driver d = it.next();
                    boolean from = pick.isEmpty() || d.getClass().getProtectionDomain().getCodeSource().getLocation().equals(urls[0]);
                    if (from && d.acceptsURL(url)) driver = d;
                } catch (ServiceConfigurationError | SQLException | LinkageError ignore) { /* 다른 드라이버를 계속 찾는다 */ }
            }
        }
        if (driver == null) throw new IllegalStateException("이 접속 URL을 처리할 JDBC 드라이버를 찾지 못했습니다. URL과 JDBC 파일을 확인하세요.");

        Properties p = new Properties();
        if (!get(q, "user").isEmpty()) p.setProperty("user", env(get(q, "user")));
        if (!get(q, "password").isEmpty()) p.setProperty("password", env(get(q, "password")));
        if (url.startsWith("jdbc:oracle:")) p.setProperty("oracle.net.CONNECT_TIMEOUT", "10000");
        if (url.startsWith("jdbc:mysql:") || url.startsWith("jdbc:mariadb:")) {
            // 저장된 값을 그대로 분석하도록 연도를 날짜로, TINYINT(1)을 참/거짓으로 바꾸지 않게 한다. URL에 적은 값이 우선한다.
            if (!url.contains("yearIsDateType=")) p.setProperty("yearIsDateType", "false");
            if (!url.contains("tinyInt1isBit=")) p.setProperty("tinyInt1isBit", "false");
        }
        Connection c = driver.connect(url, p);
        if (c == null) throw new IllegalStateException("접속 URL 형식이 올바르지 않습니다.");
        try { c.setReadOnly(true); } catch (SQLException ignore) { /* 지원하지 않는 드라이버 */ }
        c.setAutoCommit(false);
        return c;
    }

    private static String product(Connection c) throws SQLException {
        return c.getMetaData().getDatabaseProductName().toLowerCase(Locale.ROOT);
    }

    private static void test(Connection c, Writer out) throws Exception {
        DatabaseMetaData m = c.getMetaData();
        row(out, m.getDatabaseProductName() + " " + String.valueOf(m.getDatabaseProductVersion()).split("[\\r\\n]")[0],
            m.getDriverName() + " " + m.getDriverVersion());
    }

    /** 설정에 적은 스키마의 실제 이름. 같은 이름이 없으면 대소문자만 다른 것을 찾는다(Oracle은 대문자, PostgreSQL은 소문자로 저장). */
    private static String schemaName(DatabaseMetaData m, String want) throws SQLException {
        String near = null;
        try (ResultSet r = m.getSchemas()) {
            while (r.next()) {
                String s = r.getString("TABLE_SCHEM");
                if (want.equals(s)) return want;
                if (near == null && want.equalsIgnoreCase(s)) near = s;
            }
        }
        return near == null ? want : near;
    }

    private interface Source { void read(Map<String, String> into) throws SQLException; }

    /** 커멘트를 읽는다. 권한 등으로 읽지 못해도 프로파일링은 계속한다. */
    private static Map<String, String> comments(Connection c, PrintStream err, Source src) {
        Map<String, String> m = new HashMap<>();
        try { src.read(m); } catch (SQLException e) {
            err.println("NOTE:커멘트를 읽지 못했습니다: " + message(e));
            // PostgreSQL은 오류가 난 트랜잭션을 되돌려야 다음 조회를 할 수 있다
            try { c.rollback(); } catch (SQLException ignore) { /* 이어지는 조회에서 드러난다 */ }
        }
        return m;
    }

    /** 이름과 커멘트를 돌려주는 조회를 실행한다. Oracle과 Tibero는 드라이버가 커멘트를 주지 않아 사전에서 직접 읽는다. */
    private static void dictionary(Connection c, boolean fix, Map<String, String> into, String sql, String... args) throws SQLException {
        try (PreparedStatement s = c.prepareStatement(sql)) {
            for (int i = 0; i < args.length; i++) s.setString(i + 1, args[i]);
            s.setFetchSize(1000);
            try (ResultSet r = s.executeQuery()) {
                while (r.next()) {
                    byte[] b = fix ? r.getBytes(2) : null;
                    into.put(r.getString(1), b == null ? r.getString(2) : new String(b, Charset.forName("MS949")));
                }
            }
        }
    }

    private static Map<String, String> columnComments(Connection c, String db, String schema, String table, boolean fix, PrintStream err) {
        return comments(c, err, m -> {
            if (db.contains("oracle") || db.contains("tibero")) {
                dictionary(c, fix, m, "SELECT COLUMN_NAME, COMMENTS FROM ALL_COL_COMMENTS WHERE OWNER = ? AND TABLE_NAME = ? AND COMMENTS IS NOT NULL", schema, table);
                return;
            }
            try (ResultSet r = c.getMetaData().getColumns(c.getCatalog(), schema.isEmpty() ? null : schema, table, "%")) {
                while (r.next()) {
                    // _와 %는 와일드카드라서 정확히 다시 비교한다
                    String s = r.getString("TABLE_SCHEM");
                    if (!table.equals(r.getString("TABLE_NAME")) || (!schema.isEmpty() && s != null && !s.equals(schema))) continue;
                    m.put(r.getString("COLUMN_NAME"), r.getString("REMARKS"));
                }
            }
        });
    }

    private static String clean(String s) { return s == null ? "" : s.trim(); }

    /** PostgreSQL은 상속·파티션 테이블을 조회하면 하위 테이블까지 읽으므로 건수도 합산한다. 하나라도 모르면 전체를 모르는 것으로 본다. */
    private static final String PG_COUNTS =
        "WITH RECURSIVE t(root, leaf) AS ("
        + " SELECT c.oid, c.oid FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace"
        + "  WHERE c.relkind IN ('r', 'p', 'm') AND n.nspname NOT IN ('pg_catalog', 'information_schema', 'pg_toast') AND (? = '' OR n.nspname = ?)"
        + " UNION SELECT t.root, i.inhrelid FROM t JOIN pg_catalog.pg_inherits i ON i.inhparent = t.leaf),"
        + " e AS (SELECT t.root, c.relkind, c.reltuples, CASE WHEN c.relkind = 'p' THEN 0 WHEN c.reltuples > 0 THEN c.reltuples::bigint"
        + "   WHEN s.n_live_tup > 0 THEN s.n_live_tup WHEN c.relkind IN ('r', 'm') AND pg_catalog.pg_relation_size(c.oid) = 0 THEN 0"
        + "   WHEN c.reltuples = 0 AND c.relpages > 0 THEN 0 END AS cnt,"
        + "   GREATEST(s.last_analyze, s.last_autoanalyze, s.last_vacuum, s.last_autovacuum) AS at"
        + "  FROM t JOIN pg_catalog.pg_class c ON c.oid = t.leaf LEFT JOIN pg_catalog.pg_stat_all_tables s ON s.relid = c.oid)"
        + " SELECT n.nspname, c.relname, CASE WHEN COUNT(e.cnt) = COUNT(*) THEN SUM(e.cnt) END,"
        + "  to_char(MIN(CASE WHEN e.relkind <> 'p' AND e.reltuples > 0 THEN e.at END), 'YYYY-MM-DD HH24:MI')"
        + " FROM e JOIN pg_catalog.pg_class c ON c.oid = e.root JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace GROUP BY n.nspname, c.relname";

    /** DB가 딕셔너리에 저장해 둔 건수와 기준 시각. 테이블을 세지 않으며, 읽지 못해도 목록은 보여 준다. */
    private static Map<List<String>, String[]> counts(Connection c, String db, String schema, PrintStream err) {
        String sql;
        String[] args;
        if (db.contains("oracle") || db.contains("tibero")) {
            sql = "SELECT OWNER, TABLE_NAME, NUM_ROWS, TO_CHAR(LAST_ANALYZED, 'YYYY-MM-DD HH24:MI') FROM ALL_TABLES WHERE OWNER = ?";
            args = new String[]{schema};
        } else if (db.contains("postgre")) {
            sql = PG_COUNTS;
            args = new String[]{schema, schema};
        } else if (db.contains("mysql") || db.contains("mariadb")) {
            // 이 드라이버들은 목록의 스키마를 비워 두므로 여기서도 비운다
            sql = "SELECT '', TABLE_NAME, TABLE_ROWS, NULL FROM INFORMATION_SCHEMA.TABLES WHERE TABLE_SCHEMA = DATABASE() AND TABLE_TYPE <> 'VIEW'";
            args = new String[0];
        } else if (db.contains("microsoft sql server")) {
            sql = "SELECT s.name, t.name, SUM(p.rows), NULL FROM sys.tables t JOIN sys.schemas s ON s.schema_id = t.schema_id"
                + " JOIN sys.partitions p ON p.object_id = t.object_id AND p.index_id IN (0, 1) GROUP BY s.name, t.name";
            args = new String[0];
        } else return Collections.emptyMap();
        Map<List<String>, String[]> m = new HashMap<>();
        try (PreparedStatement s = c.prepareStatement(sql)) {
            running = s;
            // 잠금 등으로 늦어지면 건수 없이 목록만 보여 준다
            s.setQueryTimeout(20);
            for (int i = 0; i < args.length; i++) s.setString(i + 1, args[i]);
            s.setFetchSize(1000);
            try (ResultSet r = s.executeQuery()) {
                while (r.next()) {
                    BigDecimal n = r.getBigDecimal(3);
                    m.put(Arrays.asList(r.getString(1), r.getString(2)), new String[]{n == null ? "" : n.toBigInteger().toString(), clean(r.getString(4))});
                }
            }
        } catch (SQLException e) {
            m.clear();
            err.println("NOTE:통계건수를 읽지 못했습니다: " + message(e));
            try { c.rollback(); } catch (SQLException ignore) { /* 이어지는 조회에서 드러난다 */ }
        } finally { running = null; }
        return m;
    }

    private static void tables(Connection c, Map<String, String> q, Writer out, PrintStream err) throws Exception {
        String schema = get(q, "schema");
        DatabaseMetaData m = c.getMetaData();
        String db = product(c), want = schema.trim();
        // Oracle과 Tibero는 스키마가 많아 기본으로 접속 계정의 것만 보여 준다
        if (want.isEmpty() && (db.contains("oracle") || db.contains("tibero"))) want = m.getUserName();
        else if (!want.isEmpty()) want = db.contains("cubrid") ? want.toUpperCase(Locale.ROOT) : schemaName(m, want);
        String owner = want;
        boolean my = db.contains("mysql") || db.contains("mariadb");
        boolean own = db.contains("oracle") || db.contains("tibero");
        Map<String, String> remarks = !own ? Collections.emptyMap() : comments(c, err, x ->
            dictionary(c, get(q, "fix_korean").equals("true"), x, "SELECT TABLE_NAME, COMMENTS FROM ALL_TAB_COMMENTS WHERE OWNER = ? AND COMMENTS IS NOT NULL", owner));
        Map<List<String>, String[]> counts = counts(c, db, want, err);
        String[] unknown = {"", ""};
        try (ResultSet r = m.getTables(c.getCatalog(), want.isEmpty() ? null : want, "%", new String[]{"TABLE", "PARTITIONED TABLE", "VIEW", "MATERIALIZED VIEW"})) {
            while (r.next()) {
                String s = r.getString("TABLE_SCHEM");
                if (s == null) s = "";
                // getTables의 스키마는 _와 %가 와일드카드라서 정확히 다시 비교한다
                if (want.isEmpty() ? SYSTEM.contains(s.toUpperCase(Locale.ROOT)) : !s.isEmpty() && !s.equals(want)) continue;
                String t = r.getString("TABLE_NAME");
                String[] n = counts.getOrDefault(Arrays.asList(s, t), unknown);
                String type = r.getString("TABLE_TYPE"), remark = clean(own ? remarks.get(t) : r.getString("REMARKS"));
                // MySQL과 MariaDB는 뷰의 커멘트 자리에 VIEW라고 적는다
                if (my && "VIEW".equals(type) && remark.equals("VIEW")) remark = "";
                row(out, s, t, type, remark, n[0], n[1]);
            }
        }
    }

    private static void rows(Connection c, Map<String, String> q, Writer out, PrintStream err) throws Exception {
        String db = product(c), quote = c.getMetaData().getIdentifierQuoteString().trim();
        long max = Long.parseLong(q.getOrDefault("max", "0"));
        boolean fix = get(q, "fix_korean").equals("true");
        String from = (get(q, "schema").isEmpty() ? "" : id(get(q, "schema"), quote) + ".") + id(get(q, "table"), quote);
        List<String> names = new ArrayList<>(), kinds = new ArrayList<>(), skipped = new ArrayList<>();
        List<Integer> types = new ArrayList<>();
        try (Statement s = c.createStatement(); ResultSet r = s.executeQuery("SELECT * FROM " + from + " WHERE 1=0")) {
            ResultSetMetaData m = r.getMetaData();
            for (int i = 1; i <= m.getColumnCount(); i++) {
                int t = m.getColumnType(i);
                boolean skip = t == Types.BLOB || t == Types.BINARY || t == Types.VARBINARY || t == Types.LONGVARBINARY || t == -13
                    || t == Types.STRUCT || t == Types.REF || t == Types.SQLXML || (t == Types.ARRAY && !db.contains("postgre"))
                    // CUBRID 드라이버는 집합형을 글자로 바꾸지 못한다
                    || (db.contains("cubrid") && String.valueOf(m.getColumnTypeName(i)).toUpperCase(Locale.ROOT).matches("(SET|MULTISET|SEQUENCE|LIST)\\b.*"));
                if (skip) { skipped.add(m.getColumnLabel(i)); continue; }
                names.add(m.getColumnLabel(i));
                types.add(t);
                int p = m.getPrecision(i);
                boolean sized = p > 0 && p < 100000 && (t == Types.CHAR || t == Types.VARCHAR || t == Types.NCHAR || t == Types.NVARCHAR || t == Types.NUMERIC || t == Types.DECIMAL);
                kinds.add(m.getColumnTypeName(i) + (sized ? "(" + p + (m.getScale(i) > 0 ? "," + m.getScale(i) : "") + ")" : ""));
            }
        }
        if (!skipped.isEmpty()) err.println("NOTE:이진·집합형 등 분석할 수 없는 컬럼 제외: " + String.join(", ", skipped));
        if (names.isEmpty()) throw new IllegalStateException("분석할 수 있는 컬럼이 없습니다.");
        row(out, names.toArray(new String[0]));
        row(out, kinds.toArray(new String[0]));
        Map<String, String> remarks = columnComments(c, db, get(q, "schema"), get(q, "table"), fix, err);
        row(out, names.stream().map(n -> clean(remarks.get(n))).toArray(String[]::new));

        StringBuilder sql = new StringBuilder("SELECT ");
        for (int i = 0; i < names.size(); i++) sql.append(i == 0 ? "" : ", ").append(id(names.get(i), quote));
        sql.append(" FROM ").append(from);
        Charset ms949 = Charset.forName("MS949");
        Set<String> cut = new LinkedHashSet<>();
        try (Statement s = c.createStatement(ResultSet.TYPE_FORWARD_ONLY, ResultSet.CONCUR_READ_ONLY)) {
            running = s;
            // 전체를 메모리에 올리지 않고 나눠 읽는다
            // 음수는 MySQL 드라이버에서만 쓴다. MariaDB 드라이버는 MySQL 서버에 접속해도 받지 않는다.
            s.setFetchSize(c.getMetaData().getDriverName().toLowerCase(Locale.ROOT).contains("mysql") ? Integer.MIN_VALUE : 1000);
            if (max > 0 && max < Integer.MAX_VALUE) s.setMaxRows((int) max + 1);
            try (ResultSet r = s.executeQuery(sql.toString())) {
                String[] v = new String[names.size()];
                for (long n = 0; r.next(); n++) {
                    if (max > 0 && n >= max) { err.println("NOTE:최대 " + max + "건만 읽었습니다. 고유값과 중복 결과는 전체와 다를 수 있습니다."); break; }
                    for (int i = 0; i < v.length; i++) {
                        int t = types.get(i);
                        boolean text = t == Types.CHAR || t == Types.VARCHAR || t == Types.LONGVARCHAR;
                        String x;
                        try {
                            if (fix && text) { byte[] b = r.getBytes(i + 1); x = b == null ? null : new String(b, ms949); }
                            else x = r.getString(i + 1);
                        } catch (SQLException e) { throw new SQLException(names.get(i) + " 컬럼을 읽지 못했습니다: " + e.getMessage(), e); }
                        if (x != null) {
                            // 고정 길이 CHAR를 채우는 뒤쪽 공백은 오류가 아니므로 뺀다
                            if (t == Types.CHAR || t == Types.NCHAR) x = x.replaceAll(" +$", "");
                            else if (t == Types.FLOAT || t == Types.REAL || t == Types.DOUBLE) x = plain(x);
                            if (x.length() > TEXT_LIMIT) { x = x.substring(0, TEXT_LIMIT); cut.add(names.get(i)); }
                        }
                        v[i] = x;
                    }
                    row(out, v);
                }
            }
        }
        if (!cut.isEmpty()) err.println("NOTE:긴 값은 앞 " + TEXT_LIMIT + "자까지만 분석: " + String.join(", ", cut));
    }

    /** 1.0E10 같은 표기를 일반 숫자로 바꾼다 */
    private static String plain(String s) {
        try { return new BigDecimal(s).toPlainString(); } catch (NumberFormatException e) { return s; }
    }

    private static String id(String n, String quote) {
        if (quote.isEmpty()) {
            if (!n.matches("[\\p{L}\\p{N}_$#]+")) throw new IllegalArgumentException("사용할 수 없는 이름입니다: " + n);
            return n;
        }
        return quote + n.replace(quote, quote + quote) + quote;
    }

    /** 빈 값도 행이 사라지지 않도록 항상 따옴표로 감싼다. 쓰기에 실패하면(화면 종료, 중지) 예외로 끝난다. */
    private static void row(Writer w, String... v) throws IOException {
        for (int i = 0; i < v.length; i++) {
            if (i > 0) w.write(',');
            w.write('"');
            if (v[i] != null) w.write(v[i].indexOf('"') < 0 ? v[i] : v[i].replace("\"", "\"\""));
            w.write('"');
        }
        w.write('\n');
    }
}
