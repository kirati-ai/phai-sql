<?php
// phai-sql.monrak.net - phai-sql's own page, in the look of the other Phai sites (phai-studio's
// styles and scripts). Thai or English (?lang=, then a cookie, then the browser's language).
// The server download is on this site (files/), through /download/server, which counts it; /seen
// counts visitors (storage/counts.json, kept when the site is uploaded again). The SQL guide is
// served as static pages under /learn/. Facts come from docs/facts.md; no other product is named
// to compare.

declare(strict_types=1);

$release = json_decode((string) @file_get_contents(__DIR__ . '/release.json'), true) ?: [
    'version' => '0.1.0', 'file' => 'phai-sql-0.1.0-windows-x64.zip', 'size' => 2500000,
    'sha256' => '', 'date' => '2026-12-02', 'preview' => true,
];
$storage = __DIR__ . '/storage';
$countsFile = $storage . '/counts.json';

/** The counts, changed by $change under a lock when given. */
function counts(string $file, ?callable $change = null): array
{
    $dir = dirname($file);
    if (!is_dir($dir)) {
        @mkdir($dir, 0775, true);
    }
    $h = @fopen($file, 'c+');
    if (!$h) {
        return ['downloads' => 0, 'visitors' => 0];
    }
    flock($h, $change ? LOCK_EX : LOCK_SH);
    $c = json_decode((string) stream_get_contents($h), true) ?: [];
    $c += ['downloads' => 0, 'visitors' => 0];
    if ($change) {
        $c = $change($c);
        ftruncate($h, 0);
        rewind($h);
        fwrite($h, json_encode($c));
        fflush($h);
    }
    flock($h, LOCK_UN);
    fclose($h);
    return $c;
}

$B = rtrim(str_replace(chr(92), '/', dirname($_SERVER['SCRIPT_NAME'] ?? '/index.php')), '/') . '/';
$path = '/' . ltrim(substr(parse_url($_SERVER['REQUEST_URI'] ?? '/', PHP_URL_PATH) ?: '/', strlen($B)), '/');
$path = rtrim($path, '/');
$fileUrl = $B . 'files/' . rawurlencode($release['file']);

/** A crawler, a script or an AI collecting pages - counted as nobody. */
function is_bot(): bool
{
    $ua = strtolower($_SERVER['HTTP_USER_AGENT'] ?? '');
    return $ua === '' || (bool) preg_match('/bot|crawl|spider|slurp|curl|wget|python|httpclient|java\/|go-http|headless|preview|scan|monitor|fetch|gptbot|claude|perplexity|bytespider|facebookexternal|whatsapp|telegram|discord|slack/', $ua);
}

if ($path === '/download/server') {
    if (($_SERVER['REQUEST_METHOD'] ?? 'GET') === 'GET') {
        counts($countsFile, fn ($c) => ['downloads' => $c['downloads'] + 1] + $c);
    }
    header('Location: ' . $fileUrl, true, 302);
    exit;
}
if ($path === '/seen') {
    if (empty($_COOKIE['seen']) && !is_bot()) {
        counts($countsFile, fn ($c) => ['visitors' => $c['visitors'] + 1] + $c);
        setcookie('seen', '1', ['expires' => time() + 86400 * 365, 'path' => $B, 'samesite' => 'Lax', 'secure' => !empty($_SERVER['HTTPS'])]);
    }
    http_response_code(204);
    exit;
}
if ($path !== '' && $path !== '/index.php') {
    http_response_code(404);
}

$lang = $_GET['lang'] ?? $_COOKIE['lang'] ?? null;
if (isset($_GET['lang']) && in_array($_GET['lang'], ['th', 'en'], true)) {
    setcookie('lang', $_GET['lang'], ['expires' => time() + 86400 * 365, 'path' => $B, 'samesite' => 'Lax']);
}
if (!in_array($lang, ['th', 'en'], true)) {
    $lang = str_starts_with(strtolower($_SERVER['HTTP_ACCEPT_LANGUAGE'] ?? 'th'), 'en') ? 'en' : 'th';
}
$th = $lang === 'th';
$c = counts($countsFile);

function e(string $s): string
{
    return htmlspecialchars($s, ENT_QUOTES, 'UTF-8');
}
function v(string $f): string
{
    global $B;
    return $B . 'assets/' . $f . '?v=' . (@filemtime(__DIR__ . '/assets/' . $f) ?: 1);
}
$mb = number_format($release['size'] / 1048576, 1);
$preview = !empty($release['preview']);
$learn = $B . 'learn/' . ($th ? 'th' : 'en') . '/index.html';

$T = $th ? [
    'title' => 'phai-sql — ฐานข้อมูลของตระกูลไผ่ เขียนด้วย Rust ไฟล์ SQLite เข้ารหัสได้ ให้ AI ใช้อย่างปลอดภัย ใช้ฟรี',
    'desc' => 'phai-sql ฐานข้อมูลที่เขียนด้วย Rust อ่านและเขียนไฟล์ SQLite ได้ทั้งสองทาง เข้ารหัสได้ ให้ AI อ่านข้อมูลโดยไม่เห็นข้อมูลส่วนตัว มีเซิร์ฟเวอร์ที่โปรแกรมแบบ MySQL ต่อได้ เรียงภาษาไทยตามพจนานุกรม พร้อมคู่มือเรียน SQL ภาษาไทย 36 บท',
    'tag' => 'วิทยาทาน · ใช้ฟรี · ภาษาไทย',
    'h1' => 'ฐานข้อมูลของตระกูลไผ่ <em>ทำงานในเครื่องของคุณ ข้อมูลเป็นของคุณ</em>',
    'lead' => 'phai-sql เขียนด้วยภาษา Rust ตั้งแต่ศูนย์ อ่านและเขียนไฟล์ SQLite ได้ทั้งสองทาง เข้ารหัสไฟล์ได้ ให้ AI ใช้ข้อมูลโดยไม่เห็นเลขบัตร เบอร์โทร หรือเงินเดือน และเปิดเป็นเซิร์ฟเวอร์ให้โปรแกรมในสำนักงานต่อได้ ไม่ต้องพึ่งบริการบนคลาวด์',
    'btnDownload' => 'ดาวน์โหลดเซิร์ฟเวอร์', 'btnLearn' => 'เรียน SQL กับ Phai',
    'statTests' => 'ชุดทดสอบ SQL', 'statOs' => 'ใช้บน', 'statVersion' => 'เวอร์ชัน', 'cta' => 'ดาวน์โหลด',
    'featH' => 'ความสามารถ', 'featSub' => 'ทุกข้อทดสอบทีละคำสั่งว่าให้ผลเหมือนต้นแบบ ทั้งผลลัพธ์ ข้อความ error และไฟล์',
    'feat' => [
        ['ti-database', 'ไฟล์ที่ใครก็เปิดได้', 'เก็บข้อมูลเป็นไฟล์ SQLite มาตรฐาน โปรแกรมอื่นเปิดไฟล์ของ phai-sql ได้ และ phai-sql เปิดไฟล์ของโปรแกรมอื่นได้'],
        ['ti-code', 'SQL ครบ', 'JOIN ทุกชนิด, subquery, WITH และ WITH RECURSIVE, window function, UPSERT, RETURNING, view, trigger, JSON และ JSON5, ฟังก์ชันวันที่'],
        ['ti-lock', 'เข้ารหัสไฟล์', 'AES-256 กับ HMAC-SHA512 รูปแบบเดียวกับ SQLCipher 4 รหัสผ่านแยกรายคน กุญแจกู้คืน เปลี่ยนกุญแจได้'],
        ['ti-robot', 'ให้ AI ใช้อย่างปลอดภัย', 'AI อ่านได้อย่างเดียว คอลัมน์ส่วนตัวถูกบัง (081*****78) และใช้เดาค่าไม่ได้ จำกัดแถวและเวลา บันทึกทุกคำสั่ง'],
        ['ti-vector', 'vector สำหรับ AI', 'เก็บ embedding ในตารางธรรมดา ค้นข้อความที่ใกล้ความหมายที่สุด พร้อมทางไปสู่ RAG กับ Phai AI'],
        ['ti-language', 'ภาษาไทย', 'COLLATE THAI เรียงตามพจนานุกรม (สระหน้าเรียงตามพยัญชนะที่ตามมา) คู่มือและข้อความภาษาไทย'],
        ['ti-server', 'เซิร์ฟเวอร์', 'พูดโปรโตคอลแบบ MySQL: phpMyAdmin, PHP (mysqli, PDO), mysql และ mysqldump ใช้ได้ ผู้ใช้และสิทธิ์รายคน TLS'],
        ['ti-git-merge', 'ใช้ไฟล์เดียวกันพร้อมกัน', 'transaction, savepoint, โหมด rollback journal และ WAL อ่านหลายคนพร้อมกัน ใช้ไฟล์ร่วมกับโปรแกรมอื่นได้ด้วย lock แบบเดียวกัน'],
        ['ti-brand-rust', 'Rust ทั้งหมด', 'เขียนจากข้อกำหนด ไม่ได้ห่อโค้ดของใคร cryptography จาก RustCrypto ใช้เป็น library ในโปรแกรม Rust หรือเปิดเป็นเซิร์ฟเวอร์'],
    ],
    'proofH' => 'ถูกต้องแค่ไหน', 'proofSub' => 'ตัวเลขทุกตัววัดจริง พร้อมที่มาและข้อจำกัดในเอกสารของโปรเจกต์',
    'proof' => [
        ['622 / 622', 'ไฟล์ของชุดทดสอบ SQL มาตรฐาน ผ่านทั้งหมด: 5,729,093 query และ 210,786 statement ผิด 0'],
        ['ไฟดับได้ทุกจังหวะ', 'จำลองไฟดับทุกขั้นของการบันทึก (รวมเขียนครึ่งหน้า) ทั้งแบบปกติ WAL และเข้ารหัส ไฟล์อยู่ในสภาพก่อนหรือหลังเสมอ'],
        ['ไฟล์เสียไม่ทำให้พัง', 'ทดสอบด้วยไบต์มั่ว (fuzzing) ไฟล์ที่เสียได้คำตอบว่า "ไฟล์เสีย" ไม่ใช่โปรแกรมค้างหรือหลุด'],
    ],
    'aiH' => 'ข้อมูลของคุณ กับ AI ของคุณ', 'aiP' => 'phai-sql คือส่วนค้นหาของ RAG: เก็บเอกสารและ vector ค้นตามความหมาย และคุมสิทธิ์ว่าใครค้นอะไรได้ ข้อมูลลับถูกบังก่อนถึงมือ AI ทุกครั้ง เมื่อทำงานคู่กับ Phai AI (กำลังสร้าง) จะได้ AI ที่ตอบจากข้อมูลของคุณเอง ทำงานบนเครื่องของคุณ ไม่ต้องส่งข้อมูลออกไปไหน',
    'learnH' => 'เรียน SQL กับ Phai', 'learnP' => 'คู่มือ SQL ภาษาไทยและอังกฤษ 36 บท ตั้งแต่ SELECT แรก จนถึง window function, trigger, JSON และภาษาไทย บนข้อมูลร้านค้าฝึกหัด ทุกตัวอย่างรันจริงและตรวจผลก่อนขึ้นเว็บ', 'learnBtn' => 'เปิดคู่มือ',
    'insH' => 'ติดตั้งเซิร์ฟเวอร์', 'insSub' => 'ไฟล์เดียว ไม่ต้องลงโปรแกรมอื่นเพิ่ม',
    'ins' => [
        'ดาวน์โหลดและแตกไฟล์ <code>' . $release['file'] . '</code> ได้ <code>phai-sql-server.exe</code>',
        'ตั้งรหัสผ่านครั้งแรก: <code>phai-sql-server.exe D:\\data --set-password admin</code>',
        'เปิดเซิร์ฟเวอร์: <code>phai-sql-server.exe D:\\data --listen 127.0.0.1:3306</code> แล้วต่อด้วย Phai Database Studio, phpMyAdmin หรือ PHP ได้เลย',
    ],
    'insNote' => 'แต่ละไฟล์ .phdb ในโฟลเดอร์คือหนึ่งฐานข้อมูล ค่าเริ่มต้นฟังเฉพาะเครื่องนี้ อย่าเปิดออกอินเทอร์เน็ต ถ้าให้เครื่องอื่นต่อให้ใช้ผ่าน VPN',
    'dlH' => 'ดาวน์โหลด', 'dlName' => 'phai-sql เซิร์ฟเวอร์ สำหรับ Windows 64-bit',
    'dlDesc' => $preview ? 'รุ่นทดลอง: ใช้กับข้อมูลทดสอบหรือข้อมูลที่สำรองไว้แล้ว รุ่น 1.0 จะมี Windows Service, โปรแกรม shell และตัวสำหรับ Linux' : 'พร้อมใช้งาน',
    'dlMeta' => fn ($c) => 'ดาวน์โหลดแล้ว ' . number_format($c['downloads']) . ' ครั้ง · ' . $release['date'],
    'license' => 'ใช้ฟรีทุกงาน (MIT) · ชื่อและโลโก้ phai-sql เป็นของ Monrak Net',
    'quote' => 'เราได้เรียนรู้มากมายจากซอฟต์แวร์ของคนอื่น จึงให้ซอฟต์แวร์ตระกูลไผ่เป็นวิทยาทาน ใครก็เรียน ใช้ และต่อยอดได้ ฟรี',
    'family' => 'ตระกูลไผ่',
    'suite' => [
        ['https://phai-studio.monrak.net/', 'Phai Studio', 'เขียนโปรแกรม Windows ด้วย Rust ออกแบบหน้าจอแบบลากวาง', 'phai-studio.svg'],
        ['https://phai-dbstudio.monrak.net/', 'Phai Database Studio', 'ดูแลฐานข้อมูลทั้งไฟล์และเซิร์ฟเวอร์ หน้าจอภาษาไทย', 'phai-dbstudio.png'],
        ['https://phai-erp.monrak.net/', 'Phai ERP', 'ERP ภาษาไทย จัดซื้อ ขาย คลัง ผลิต บัญชี และภาษีไทย', 'phai-erp.svg'],
        ['https://phai-desk.monrak.net/', 'Phai Desk', 'รีโมทและดูแลเครื่อง Windows ในสำนักงาน', 'phai-desk.svg'],
        ['https://phai-suite.monrak.net/', 'Phai Suite', 'เซิร์ฟเวอร์สำนักงานสำเร็จรูป ลงครั้งเดียวได้ Phai ERP และ Phai Desk', 'phai-suite.svg'],
        ['https://www.monrak.net/#products', 'Phai Sign', 'เร็ว ๆ นี้ · ให้คู่ค้าและลูกค้านอกบริษัทเซ็นเอกสารออนไลน์ได้ ผลกลับเข้า Phai ERP พร้อมหลักฐานการลงนาม', 'phai-sign.svg'],
        ['https://www.monrak.net/#products', 'Phai AI', 'อยู่ในแผน · กล่อง AI ที่ตั้งในบริษัท ถามข้อมูลและเอกสารของบริษัทเป็นภาษาคนได้ ข้อมูลไม่ออกไปนอกบริษัท', 'ti-sparkles'],
        ['https://www.monrak.net/#products', 'PhaiCity', 'เร็ว ๆ นี้ · เกมสร้างและบริหารเมือง 3 มิติธีมไทย เล่นบนเว็บเบราว์เซอร์', 'phaicity.png'],
    ],
    'moreH' => 'ซอฟต์แวร์อื่นจาก Monrak Net',
    'more' => [
        ['https://desktopserver.monrak.net/', 'Monrak Desktop Server', 'Apache, MySQL และ PHP บน Windows ติดตั้งครั้งเดียวใช้ได้ทันที', 'desktopserver.png'],
        ['https://desktopaccess.monrak.net/', 'Monrak Desktop Access', 'รีโมตเดสก์ท็อปสำหรับองค์กร ใช้ผ่าน LAN และ VPN ไม่พึ่งเซิร์ฟเวอร์ภายนอก', 'desktopaccess.png'],
        ['https://www.monrak.net/', 'Monrak Net', 'บ้านของซอฟต์แวร์ตระกูลไผ่ ตั้งแต่ปี 2545', 'monrak.png'],
    ],
] : [
    'title' => 'phai-sql — the Phai family\'s database, in Rust: SQLite files, encryption, safe for AI, free',
    'desc' => 'phai-sql, a database written in Rust: it reads and writes SQLite files both ways, encrypts them, lets an AI read without seeing private data, serves programs that speak MySQL\'s protocol, sorts Thai in dictionary order, with a 36-chapter SQL guide in Thai and English.',
    'tag' => 'A gift of knowledge · Free · Thai first',
    'h1' => 'The Phai family\'s database <em>on your own machine, your data your own</em>',
    'lead' => 'phai-sql is written in Rust from the ground up. It reads and writes SQLite files both ways, encrypts them, lets an AI use your data without seeing ID numbers, phone numbers or salaries, and runs as a server for the office\'s programs. No cloud service needed.',
    'btnDownload' => 'Download the server', 'btnLearn' => 'Learn SQL with Phai',
    'statTests' => 'SQL test suite', 'statOs' => 'Runs on', 'statVersion' => 'Version', 'cta' => 'Download',
    'featH' => 'What it does', 'featSub' => 'Each checked statement by statement to give the same results, error messages and file as the reference',
    'feat' => [
        ['ti-database', 'Files anyone can open', 'Data kept in standard SQLite files: other programs open phai-sql\'s files, and phai-sql opens theirs'],
        ['ti-code', 'Full SQL', 'Every kind of JOIN, subqueries, WITH and WITH RECURSIVE, window functions, UPSERT, RETURNING, views, triggers, JSON and JSON5, date functions'],
        ['ti-lock', 'Encrypted files', 'AES-256 and HMAC-SHA512 in SQLCipher 4\'s format; a password for each person, a recovery key, re-keying'],
        ['ti-robot', 'Safe for AI', 'An AI only reads; private columns come masked (081*****78) and can\'t be used to guess; row and time limits; every statement logged'],
        ['ti-vector', 'Vectors for AI', 'Embeddings in ordinary tables, nearest-meaning search, and the way to RAG with Phai AI'],
        ['ti-language', 'Thai', 'COLLATE THAI: Thai dictionary order (a leading vowel sorts by the consonant after it); a Thai guide and messages'],
        ['ti-server', 'A server', 'Speaks MySQL\'s protocol: phpMyAdmin, PHP (mysqli, PDO), mysql and mysqldump work; users and rights; TLS'],
        ['ti-git-merge', 'One file, many users', 'Transactions, savepoints, rollback-journal and WAL modes, many readers at once, the file shared with other programs through the same locks'],
        ['ti-brand-rust', 'All Rust', 'Written from the specifications, wrapping nobody\'s code; cryptography from RustCrypto; a library in Rust programs or a server'],
    ],
    'proofH' => 'How correct it is', 'proofSub' => 'Every number measured, with its source and limits in the project\'s documents',
    'proof' => [
        ['622 / 622', 'files of the standard SQL test suite pass: 5,729,093 queries and 210,786 statements, 0 wrong'],
        ['Power cut at any moment', 'a cut simulated at every step of a commit (half-written pages too), plain, WAL and encrypted: the file is always as before or after'],
        ['A damaged file is no crash', 'fuzzed with random bytes: a damaged file gets the answer "damaged", never a hang or a crash'],
    ],
    'aiH' => 'Your data, your AI', 'aiP' => 'phai-sql is the retrieval half of RAG: it keeps the documents and vectors, searches by meaning, and decides who may find what; private data is masked before any AI sees it. Paired with Phai AI (in the making), you get an AI that answers from your own data, on your own machine, with nothing sent away.',
    'learnH' => 'Learn SQL with Phai', 'learnP' => 'An SQL guide in Thai and English, 36 chapters from the first SELECT to window functions, triggers, JSON and Thai text, on a practice shop. Every example is run and its result checked before the site is built.', 'learnBtn' => 'Open the guide',
    'insH' => 'Installing the server', 'insSub' => 'One file, nothing else to install',
    'ins' => [
        'Download and unpack <code>' . $release['file'] . '</code>: you get <code>phai-sql-server.exe</code>',
        'Set a password the first time: <code>phai-sql-server.exe D:\\data --set-password admin</code>',
        'Start it: <code>phai-sql-server.exe D:\\data --listen 127.0.0.1:3306</code>, then connect with Phai Database Studio, phpMyAdmin or PHP',
    ],
    'insNote' => 'Each .phdb file in the folder is one database. By default it listens on this machine only; never open it to the internet, use a VPN for other machines.',
    'dlH' => 'Download', 'dlName' => 'phai-sql server for 64-bit Windows',
    'dlDesc' => $preview ? 'A preview: for test data, or data you have backed up. 1.0 brings a Windows service, a shell program and a Linux build.' : 'Ready for use',
    'dlMeta' => fn ($c) => number_format($c['downloads']) . ' downloads · ' . $release['date'],
    'license' => 'Free for any work (MIT) · The phai-sql name and logo are Monrak Net\'s',
    'quote' => 'We have learned a great deal from other people\'s software, so we give the Phai family of software to everyone as a gift of knowledge: anyone may learn from it, use it and build on it, free.',
    'family' => 'The Phai family',
    'suite' => [
        ['https://phai-studio.monrak.net/', 'Phai Studio', 'Build Windows programs in Rust, screens designed by drag and drop', 'phai-studio.svg'],
        ['https://phai-dbstudio.monrak.net/', 'Phai Database Studio', 'Care for databases, files and servers, in Thai', 'phai-dbstudio.png'],
        ['https://phai-erp.monrak.net/', 'Phai ERP', 'A Thai ERP: purchasing, sales, inventory, production, accounting and Thai tax', 'phai-erp.svg'],
        ['https://phai-desk.monrak.net/', 'Phai Desk', 'Remote support and care for the office\'s Windows computers', 'phai-desk.svg'],
        ['https://phai-suite.monrak.net/', 'Phai Suite', 'A ready-made office server: Phai ERP and Phai Desk in one install', 'phai-suite.svg'],
        ['https://www.monrak.net/#products', 'Phai Sign', 'Coming soon · Partners and customers sign documents online, the result back in Phai ERP with proof of signing', 'phai-sign.svg'],
        ['https://www.monrak.net/#products', 'Phai AI', 'Planned · An AI box in the company: ask its data and documents in plain words, nothing leaves the company', 'ti-sparkles'],
        ['https://www.monrak.net/#products', 'PhaiCity', 'Coming soon · A 3D city-building game with a Thai look, played in the browser', 'phaicity.png'],
    ],
    'moreH' => 'More from Monrak Net',
    'more' => [
        ['https://desktopserver.monrak.net/', 'Monrak Desktop Server', 'Apache, MySQL and PHP on Windows, installed once and ready', 'desktopserver.png'],
        ['https://desktopaccess.monrak.net/', 'Monrak Desktop Access', 'Remote desktop for organizations over LAN and VPN, no outside server', 'desktopaccess.png'],
        ['https://www.monrak.net/', 'Monrak Net', 'The home of the Phai family, since 2002', 'monrak.png'],
    ],
];

$base = 'https://phai-sql.monrak.net/';
?><!doctype html>
<html lang="<?= $lang ?>">
<head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <title><?= e($T['title']) ?></title>
    <meta name="description" content="<?= e($T['desc']) ?>">
    <link rel="canonical" href="<?= $base ?>">
    <link rel="alternate" hreflang="th" href="<?= $base ?>?lang=th">
    <link rel="alternate" hreflang="en" href="<?= $base ?>?lang=en">
    <meta property="og:title" content="phai-sql">
    <meta property="og:description" content="<?= e($T['desc']) ?>">
    <meta property="og:type" content="website">
    <meta property="og:image" content="<?= $base ?>assets/logo.png">
    <link rel="icon" href="<?= v('logo.png') ?>" type="image/png">
    <link rel="stylesheet" href="<?= v('tabler-icons/tabler-icons.min.css') ?>">
    <link rel="stylesheet" href="<?= v('site.css') ?>">
</head>
<body>
<div id="grid-bg" aria-hidden="true"></div>

<header class="top">
    <div class="wrap top-row">
        <a class="brand" href="<?= $B ?>"><img src="<?= v('logo.png') ?>" alt="" width="34" height="34"><span><small>MONRAK</small><b>phai-sql</b></span></a>
        <nav class="nav">
            <a class="hide-sm" href="#features"><i class="ti ti-sparkles"></i> <?= e($T['featH']) ?></a>
            <a class="hide-sm" href="#proof"><i class="ti ti-shield-check"></i> <?= e($T['proofH']) ?></a>
            <a class="hide-sm" href="<?= $learn ?>"><i class="ti ti-school"></i> <?= e($T['learnH']) ?></a>
            <a class="hide-sm" href="#install"><i class="ti ti-package"></i> <?= e($T['insH']) ?></a>
            <a class="lang" href="?lang=<?= $th ? 'en' : 'th' ?>"><i class="ti ti-world"></i> <?= $th ? 'EN' : 'ไทย' ?></a>
            <a class="cta" href="#download"><?= e($T['cta']) ?> <i class="ti ti-arrow-right"></i></a>
        </nav>
    </div>
</header>

<main>
<section class="hero">
    <div class="wrap hero-row">
        <div>
            <span class="label"><i class="ti ti-bolt"></i> <?= e($T['tag']) ?></span>
            <h1><?= $T['h1'] ?></h1>
            <p class="lead"><?= e($T['lead']) ?></p>
            <div class="actions">
                <a class="btn btn-primary" href="#download"><i class="ti ti-download"></i> <?= e($T['btnDownload']) ?></a>
                <a class="btn btn-ghost" href="<?= $learn ?>"><i class="ti ti-school"></i> <?= e($T['btnLearn']) ?></a>
            </div>
            <div class="stats">
                <div><small><?= e($T['statTests']) ?></small><b>622 / 622</b></div>
                <div><small><?= e($T['statOs']) ?></small><b>Windows</b></div>
                <div><small><?= e($T['statVersion']) ?></small><b><?= e($release['version']) ?><?= $preview ? ($th ? ' ทดลอง' : ' preview') : '' ?></b></div>
            </div>
        </div>
        <div class="hero-art" aria-hidden="true"><img src="<?= v('logo.png') ?>" alt="" width="300" height="300"></div>
    </div>
</section>

<section id="features" class="section tint">
    <div class="wrap">
        <span class="label">Features</span>
        <h2><?= e($T['featH']) ?></h2>
        <p class="sub"><?= e($T['featSub']) ?></p>
        <div class="grid g3">
            <?php foreach ($T['feat'] as [$icon, $h, $p]): ?>
                <article class="card"><div class="icon"><i class="ti <?= $icon ?>"></i></div><h3><?= e($h) ?></h3><p><?= e($p) ?></p></article>
            <?php endforeach ?>
        </div>
    </div>
</section>

<section id="proof" class="section">
    <div class="wrap">
        <span class="label">Tested</span>
        <h2><?= e($T['proofH']) ?></h2>
        <p class="sub"><?= e($T['proofSub']) ?></p>
        <div class="grid g3">
            <?php foreach ($T['proof'] as [$h, $p]): ?>
                <article class="card"><h3><?= e($h) ?></h3><p><?= e($p) ?></p></article>
            <?php endforeach ?>
        </div>
    </div>
</section>

<section id="ai" class="section tint">
    <div class="wrap">
        <span class="label">AI</span>
        <h2><?= e($T['aiH']) ?></h2>
        <p class="sub"><?= e($T['aiP']) ?></p>
    </div>
</section>

<section id="learn" class="section">
    <div class="wrap">
        <span class="label">Guide</span>
        <h2><?= e($T['learnH']) ?></h2>
        <p class="sub"><?= e($T['learnP']) ?></p>
        <p><a class="btn btn-ghost" href="<?= $learn ?>"><i class="ti ti-book"></i> <?= e($T['learnBtn']) ?></a></p>
    </div>
</section>

<section id="install" class="section tint">
    <div class="wrap">
        <span class="label">Install</span>
        <h2><?= e($T['insH']) ?></h2>
        <p class="sub"><?= e($T['insSub']) ?></p>
        <div class="grid g3">
            <?php foreach ($T['ins'] as $i => $s): ?>
                <article class="card step"><span class="num"><?= $i + 1 ?></span><p><?= $s ?></p></article>
            <?php endforeach ?>
        </div>
        <p class="note mt"><i class="ti ti-shield-exclamation"></i> <?= e($T['insNote']) ?></p>
    </div>
</section>

<section id="download" class="section">
    <div class="wrap">
        <span class="label">Download</span>
        <h2><?= e($T['dlH']) ?></h2>
        <div class="card main file mt">
            <div>
                <h3><?= e($T['dlName']) ?></h3>
                <p><?= e($T['dlDesc']) ?></p>
                <details><summary><code><?= e($release['file']) ?></code></summary><?php if ($release['sha256']): ?><small>SHA-256 <code class="sha"><?= e($release['sha256']) ?></code></small><?php endif ?></details>
            </div>
            <a class="btn btn-primary" href="<?= $B ?>download/server" rel="nofollow"><i class="ti ti-download"></i> <?= $mb ?> MB</a>
        </div>
        <p class="note mt"><?= e($T['dlMeta']($c)) ?></p>
    </div>
</section>
</main>

<footer class="foot">
    <div class="wrap">
        <p class="note"><?= e($T['license']) ?></p>
        <blockquote><?= e($T['quote']) ?></blockquote>
        <h3><?= e($T['family']) ?></h3>
        <div class="grid g3 family">
            <?php foreach ($T['suite'] as [$href, $b, $s, $logo]): ?>
                <a class="card" href="<?= $href ?>"><?php if (str_starts_with($logo, 'ti-')): ?><span class="family-logo icon-only"><i class="ti <?= $logo ?>"></i></span><?php else: ?><img class="family-logo" src="<?= v('family/' . $logo) ?>" alt="" width="40" height="40" loading="lazy"><?php endif ?><b><?= e($b) ?></b><span><?= e($s) ?></span></a>
            <?php endforeach ?>
        </div>
        <h3 class="mt"><?= e($T['moreH']) ?></h3>
        <div class="grid g3 family">
            <?php foreach ($T['more'] as [$href, $b, $s, $logo]): ?>
                <a class="card" href="<?= $href ?>"><?php if (str_starts_with($logo, 'ti-')): ?><span class="family-logo icon-only"><i class="ti <?= $logo ?>"></i></span><?php else: ?><img class="family-logo" src="<?= v('family/' . $logo) ?>" alt="" width="40" height="40" loading="lazy"><?php endif ?><b><?= e($b) ?></b><span><?= e($s) ?></span></a>
            <?php endforeach ?>
        </div>
        <p class="copy">© 2026 <a href="https://www.monrak.net/">Monrak Net</a> · <?= $th ? 'ทำด้วยความรักในอินเทอร์เน็ต' : 'made with a love of the internet' ?></p>
    </div>
</footer>

<script src="<?= v('thai-wrap.js') ?>"></script>
<script src="<?= v('site.js') ?>"></script>
<script>
// A visitor is counted once a person does something on the page, not when a robot only opens it.
(() => {
    let done = false;
    const seen = () => {
        if (done) return;
        done = true;
        ['pointermove', 'scroll', 'touchstart', 'keydown'].forEach((e) => removeEventListener(e, seen));
        setTimeout(() => navigator.sendBeacon && navigator.sendBeacon('<?= $B ?>seen'), 800);
    };
    ['pointermove', 'scroll', 'touchstart', 'keydown'].forEach((e) => addEventListener(e, seen, { passive: true }));
})();
</script>
</body>
</html>
