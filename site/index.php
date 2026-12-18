<?php
// phai-sql.monrak.net - Phai SQL's own page, in the look of the other Phai sites (phai-studio's
// styles and scripts). Thai or English (?lang=, then a cookie, then the browser's language).
// The server download is on this site (files/), through /download/server, which counts it; /seen
// counts visitors (storage/counts.json, kept when the site is uploaded again). The SQL guide is
// served as static pages under /learn/. Facts come from docs/facts.md; no other product is named
// to compare.

declare(strict_types=1);

$release = json_decode((string) @file_get_contents(__DIR__ . '/release.json'), true) ?: [
    'version' => '0.2.0', 'file' => 'phai-sql-0.2.0-windows-x64.zip', 'size' => 2500000,
    'sha256' => '', 'date' => '2026-12-16', 'preview' => true,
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

$linux = $release['linux'] ?? null;
$arm = $release['linux_arm64'] ?? null;
foreach (['/download/linux' => $linux, '/download/linux-arm64' => $arm] as $route => $file) {
    if ($path === $route && $file) {
        if (($_SERVER['REQUEST_METHOD'] ?? 'GET') === 'GET') {
            counts($countsFile, fn ($c) => ['downloads' => $c['downloads'] + 1] + $c);
        }
        header('Location: ' . $B . 'files/' . rawurlencode($file['file']), true, 302);
        exit;
    }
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
    'title' => 'ฐานข้อมูลไผ่ · Phai SQL — ฐานข้อมูลของตระกูลไผ่ เขียนด้วย Rust ไฟล์ SQLite เข้ารหัสได้ ให้ AI ใช้อย่างปลอดภัย ใช้ฟรี',
    'desc' => 'Phai SQL ฐานข้อมูลที่เขียนด้วย Rust อ่านและเขียนไฟล์ SQLite ได้ทั้งสองทาง เข้ารหัสได้ ให้ AI อ่านข้อมูลโดยไม่เห็นข้อมูลส่วนตัว มีเซิร์ฟเวอร์ที่โปรแกรมแบบ MySQL ต่อได้ เรียงภาษาไทยตามพจนานุกรม พร้อมคู่มือเรียน SQL ภาษาไทย 36 บท',
    'tag' => 'วิทยาทาน · ใช้ฟรี · ภาษาไทย',
    'h1' => 'ฐานข้อมูลของตระกูลไผ่ <em>ทำงานในเครื่องของคุณ ข้อมูลเป็นของคุณ</em>',
    'lead' => 'Phai SQL เขียนด้วยภาษา Rust ตั้งแต่ศูนย์ อ่านและเขียนไฟล์ SQLite ได้ทั้งสองทาง เข้ารหัสไฟล์ได้ ให้ AI ใช้ข้อมูลโดยไม่เห็นเลขบัตร เบอร์โทร หรือเงินเดือน และเปิดเป็นเซิร์ฟเวอร์ให้โปรแกรมในสำนักงานต่อได้ ไม่ต้องพึ่งบริการบนคลาวด์ วัดจริงแล้วเร็วกว่า SQLite ที่เขียนด้วย C และ MySQL ในงานส่วนใหญ่',
    'btnDownload' => 'ดาวน์โหลดเซิร์ฟเวอร์', 'btnLearn' => 'เรียน SQL กับ Phai',
    'statTests' => 'ชุดทดสอบ SQL', 'statOs' => 'ใช้บน', 'statVersion' => 'เวอร์ชัน', 'cta' => 'ดาวน์โหลด',
    'featH' => 'ความสามารถ', 'featSub' => 'ทุกข้อทดสอบทีละคำสั่งว่าให้ผลเหมือนต้นแบบ ทั้งผลลัพธ์ ข้อความ error และไฟล์',
    'feat' => [
        ['ti-database', 'ไฟล์ที่ใครก็เปิดได้', 'เก็บข้อมูลเป็นไฟล์ SQLite มาตรฐาน โปรแกรมอื่นเปิดไฟล์ของ Phai SQL ได้ และ Phai SQL เปิดไฟล์ของโปรแกรมอื่นได้'],
        ['ti-code', 'SQL ครบ', 'JOIN ทุกชนิด, subquery, WITH และ WITH RECURSIVE, window function, UPSERT, RETURNING, view, trigger, JSON และ JSON5, ฟังก์ชันวันที่'],
        ['ti-lock', 'เข้ารหัสไฟล์', 'AES-256 กับ HMAC-SHA512 รูปแบบเดียวกับ SQLCipher 4 รหัสผ่านแยกรายคน กุญแจกู้คืน เปลี่ยนกุญแจได้'],
        ['ti-robot', 'ให้ AI ใช้อย่างปลอดภัย', 'AI อ่านได้อย่างเดียว คอลัมน์ส่วนตัวถูกบัง (081*****78) และใช้เดาค่าไม่ได้ จำกัดแถวและเวลา บันทึกทุกคำสั่ง'],
        ['ti-vector', 'vector สำหรับ AI', 'เก็บ embedding ในตารางธรรมดา ค้นข้อความที่ใกล้ความหมายที่สุด พร้อมทางไปสู่ RAG กับ Phai AI'],
        ['ti-language', 'ภาษาไทย', 'COLLATE THAI เรียงตามพจนานุกรม (สระหน้าเรียงตามพยัญชนะที่ตามมา) คู่มือและข้อความภาษาไทย'],
        ['ti-server', 'เซิร์ฟเวอร์', 'พูดโปรโตคอลแบบ MySQL: phpMyAdmin, PHP (mysqli, PDO), mysql และ mysqldump ใช้ได้ ผู้ใช้และสิทธิ์รายคน TLS'],
        ['ti-git-merge', 'ใช้ไฟล์เดียวกันพร้อมกัน', 'transaction, savepoint, โหมด rollback journal และ WAL อ่านหลายคนพร้อมกัน ใช้ไฟล์ร่วมกับโปรแกรมอื่นได้ด้วย lock แบบเดียวกัน'],
        ['ti-brand-rust', 'Rust ทั้งหมด', 'เขียนจากข้อกำหนด ไม่ได้ห่อโค้ดของใคร cryptography จาก RustCrypto ใช้เป็น library ในโปรแกรม Rust หรือเปิดเป็นเซิร์ฟเวอร์'],
    ],
    'newsH' => 'มีอะไรใหม่', 'newsSub' => 'งานล่าสุดของ Phai SQL ทุกข้อมีเทสต์ ตัวเลขวัดจริง',
    'newsMore' => 'ทั้งหมดใน CHANGELOG บน GitHub',
    'news' => [
        ['ti-certificate', '16 ธ.ค. 2569', 'ใบรับรองของเครื่องยนต์และเซิร์ฟเวอร์', 'ทุกข้อมีหลักฐานที่รันได้: รูปแบบไฟล์ SQLite, sqllogictest 622 จาก 622, SQLCipher 4, ไฟดับทุกจุดเขียน, fuzz และขีดจำกัดของ SQLite 13 จาก 15 ข้อ ตอบด้วยคำเดียวกับ SQLite เซิร์ฟเวอร์ตรวจกับไคลเอนต์ MySQL จริงและ fuzz ก่อนและหลัง login'],
        ['ti-files', '16 ธ.ค. 2569', 'ATTACH DATABASE', 'ต่อไฟล์ฐานข้อมูลอื่นได้ 10 ไฟล์ อ่านและเขียนตาราง ดัชนี view และ trigger ของไฟล์ที่ต่อ หนึ่ง transaction เขียนได้ไฟล์เดียว ไฟล์ที่สองถูกปฏิเสธชัดเจน'],
        ['ti-users', '16 ธ.ค. 2569', 'คิวที่เป็นธรรม', 'หลายคนเขียนไฟล์เดียวกันในโปรแกรมเดียว ได้คิวตามลำดับที่มา คนอ่านที่รอเข้าคิวเดียวกัน ไม่มีใครรอนานผิดปกติ'],
        ['ti-shield-check', '16 ธ.ค. 2569', 'ทนขึ้น', 'คำสั่งซ้อนลึกบนสแตกเล็กไม่ล้ม, ไฟล์เสียที่ fuzz เจอไม่ขยายไฟล์อีก, ดิสก์เต็มกลาง commit คืนไฟล์เดิม, DECIMAL และ b\'0101\' แบบ MySQL, ชุดทดสอบของ Phai ERP 14 ชุดผ่าน'],
        ['ti-database-import', '6 ธ.ค. 2569', 'นำเข้าสคริปต์ MySQL / MariaDB', 'ไฟล์ .sql จาก mysqldump หรือ phpMyAdmin เข้า Phai SQL ได้ตรงๆ ด้วย phai-sql-server --import หรือปุ่มใน Phai Database Studio เข้าทั้งหมดหรือไม่เข้าเลย ทดสอบกับ Phai ERP 125 ตาราง 8,957 แถว ตรงทุกตาราง และแปลงสคริปต์ MySQL เป็น SQL ของ Phai SQL ได้'],
        ['ti-building-store', '6 ธ.ค. 2569', 'Phai ERP บน Phai SQL ก้าวแรก', 'ติดตั้งผ่านหน้าติดตั้งจริงของ ERP ชุดทดสอบติดตั้ง ข้อมูลหลัก และคลังสินค้า ผ่านครบ ซื้อ ขาย ผลิต บัญชี ผ่านเกือบหมด'],
        ['ti-sql', '6 ธ.ค. 2569', 'SQL แบบ MySQL รับเพิ่ม', 'ฟังก์ชันวันที่ (ตรวจกับ MySQL 8.0.27 ตรงทั้ง 81 ข้อ), ON UPDATE CURRENT_TIMESTAMP, UPDATE ... JOIN, SELECT ... FOR UPDATE, DROP DATABASE และเขตเวลาของเซิร์ฟเวอร์ --time-zone +07:00'],
        ['ti-brand-rust', '5 ธ.ค. 2569', 'Rust เร็วกว่า C: วัดใหม่ทั้งชุด', 'เทียบ SQLite (ภาษา C) ชนะ 8 จาก 9 งาน commit ทีละแถวที่เคยแพ้ 1.3 เท่า ตอนนี้เสมอ ผ่านเซิร์ฟเวอร์ commit ทีละแถวชนะ MySQL ทุกรอบ'],
        ['ti-restore', '5 ธ.ค. 2569', 'คืนข้อมูลจาก backup ขณะไฟล์เปิดอยู่', 'restore_from เขียน backup ทับฐานข้อมูลที่โปรแกรมอื่นเปิดอยู่ในทรานแซกชันเดียว แบบ backup API ของ SQLite ทุกคนเห็นของเก่าหรือของใหม่ ไม่เห็นครึ่งๆ ไฟดับก็ไม่เสีย Phai Database Studio ใช้แล้ว'],
        ['ti-app-window', '4 ธ.ค. 2569', 'ทุกโปรแกรมของ Phai Studio ใช้ Phai SQL', 'โปรแกรมที่สร้างด้วย Phai Studio เปิดไฟล์ฐานข้อมูลด้วย Phai SQL เป็นค่าเริ่มต้น ไม่มี SQLite ภาษา C ข้างใน ใส่รหัสผ่านเมื่อไรไฟล์ก็เข้ารหัสทันที'],
        ['ti-brand-ubuntu', '4 ธ.ค. 2569', 'Phai SQL บน Linux', 'ไฟล์เดียวสำหรับ Linux 64-bit พร้อมตัวติดตั้งเป็น service (OpenRC, systemd) ทดสอบบน Alpine ทั้ง PHP, การเข้ารหัสฐานข้อมูล และ reboot'],
        ['ti-certificate', '4 ธ.ค. 2569', 'TLS ด้วย Rust ล้วน', 'ใช้ไฟล์ใบรับรอง PEM (เช่นของ Let\'s Encrypt) ได้ทุกระบบ ด้วย rustls กับ RustCrypto ไม่พึ่ง OpenSSL ทดสอบกับ mysql และ PHP ทั้ง TLS 1.3 และ 1.2'],
        ['ti-lock', '4 ธ.ค. 2569', 'เซิร์ฟเวอร์เปิดฐานข้อมูลเข้ารหัสได้', 'PHAI CREATE DATABASE ... ENCRYPTED และ UNLOCK สั่งจากโปรแกรม MySQL ตัวไหนก็ได้ ทั้ง Windows และ Linux เฉพาะเจ้าของ รหัสผ่านไม่ลง log (REMEMBER KEY เฉพาะ Windows)'],
        ['ti-shield-check', '4 ธ.ค. 2569', 'พิสูจน์ว่าไม่มีอะไรหลุดลงดิสก์', 'เทสต์ค้นข้อความลับในไฟล์ ใน journal และในไฟล์ชั่วคราว ระหว่างที่งานยังทำอยู่ ไม่พบ'],
        ['ti-bug-off', '3 ธ.ค. 2569', 'ไฟล์เสียไม่ทำให้ล่ม', 'ไฟล์เสียสองแบบที่ fuzzing เจอ ตอบว่าไฟล์เสียแทนการล่ม'],
        ['ti-school', '2 ธ.ค. 2569', 'เรียน SQL กับ Phai', 'คู่มือภาษาไทยและอังกฤษ 36 บท ทุกตัวอย่างรันบน Phai SQL และ SQLite'],
    ],
    'secH' => 'ขโมยไฟล์ไป ก็อ่านไม่ได้', 'secNav' => 'ปลอดภัย',
    'secSub' => 'ไฟล์ที่ Phai SQL เข้ารหัส ถ้าไม่มีรหัสผ่าน จะไม่เห็นอะไรเลย ไม่ใช่แค่ไม่เห็นข้อมูล แต่ไม่เห็นแม้แต่ชื่อตาราง ทั้งไฟล์เป็นไบต์สุ่ม',
    'sec' => [
        ['ti-eye-off', 'ไม่เห็นแม้แต่ชื่อตาราง', 'ทุกหน้าของไฟล์เข้ารหัสด้วย AES-256 รวมหัวไฟล์และโครงสร้าง โปรแกรมฐานข้อมูลทั่วไปเปิดแล้วได้คำตอบว่า "ไม่ใช่ฐานข้อมูล"'],
        ['ti-key', 'รหัสผิดตัวเดียวก็เปิดไม่ได้', 'กุญแจได้จากรหัสผ่านผ่าน PBKDF2-HMAC-SHA512 256,000 รอบ การเดารหัสทีละตัวจึงช้ามากโดยตั้งใจ'],
        ['ti-fingerprint', 'แก้ไฟล์แม้ 1 bit ก็รู้', 'ทุกหน้ามีลายเซ็น HMAC-SHA512 ตรวจก่อนอ่านทุกครั้ง หน้าที่ถูกแก้ถูกปฏิเสธ ไม่ถูกอ่านเป็นข้อมูลผิดๆ'],
        ['ti-files', 'ไฟล์ข้างเคียงก็ไม่รั่ว', 'journal, WAL และไฟล์ชั่วคราวตอนเรียงข้อมูลใหญ่ เข้ารหัสทั้งหมด ข้อมูลไม่เคยลงดิสก์เป็นข้อความที่อ่านได้'],
        ['ti-users', 'รหัสผ่านแยกรายคน', 'แต่ละคนมีรหัสของตัวเอง เพิ่มหรือถอดคนออกได้ มีกุญแจกู้คืนไว้พิมพ์เก็บ และใช้บัญชี Windows แทนการพิมพ์รหัสได้'],
        ['ti-test-pipe', 'พิสูจน์ด้วยเทสต์', 'เทสต์ค้นหาข้อความลับในทุกไฟล์ที่ลงดิสก์จริง ระหว่างที่งานยังทำอยู่ และเปิดสลับกับ SQLCipher 4 ได้ทั้งสองทาง'],
    ],
    'secNote' => 'ข้อควรรู้: การเข้ารหัสต้องเปิดใช้ (ไฟล์ที่ไม่ตั้งรหัสเป็นไฟล์ SQLite ธรรมดา) ใช้ได้ในโปรแกรมที่เขียนด้วย Rust, ใน Phai Database Studio และผ่านเซิร์ฟเวอร์ทั้งบน Windows และ Linux (คำสั่ง PHAI ส่วน REMEMBER KEY ที่ให้เซิร์ฟเวอร์เปิดเองมีเฉพาะ Windows) · ลืมรหัสผ่านและไม่มีกุญแจกู้คืน ไม่มีใครเปิดได้ แม้แต่เรา · ขนาดไฟล์ยังบอกได้ว่ามีข้อมูลมากแค่ไหน · การเข้ารหัสปกป้องไฟล์ที่ถูกขโมยไป ไม่ใช่เครื่องที่กำลังเปิดฐานข้อมูลอยู่',
    'proofH' => 'ถูกต้องแค่ไหน', 'proofSub' => 'ตัวเลขทุกตัววัดจริง พร้อมที่มาและข้อจำกัดในเอกสารของโปรเจกต์',
    'proof' => [
        ['622 / 622', 'ไฟล์ของชุดทดสอบ SQL มาตรฐาน ผ่านทั้งหมด: 5,729,093 query และ 210,786 statement ผิด 0 (รันล่าสุด 16 ธ.ค. 2569)'],
        ['ไฟดับได้ทุกจังหวะ', 'จำลองไฟดับทุกขั้นของการบันทึก (รวมเขียนครึ่งหน้า) ทั้งแบบปกติ WAL และเข้ารหัส ไฟล์อยู่ในสภาพก่อนหรือหลังเสมอ'],
        ['ไฟล์เสียไม่ทำให้พัง', 'ทดสอบด้วยไบต์มั่ว (fuzzing) ไฟล์ที่เสียได้คำตอบว่า "ไฟล์เสีย" ไม่ใช่โปรแกรมค้างหรือหลุด'],
    ],
    'speedH' => 'Rust เร็วกว่า C', 'speedSub' => 'Phai SQL เขียนด้วย Rust วัดจริงเทียบกับ SQLite ที่เขียนด้วย C และ MySQL ที่เขียนด้วย C++ บนเครื่องเดียวกัน ตั้งค่าให้เท่ากันทุกตัว แสดงทั้งข้อที่เร็วกว่าและข้อที่ยังไม่เร็วกว่า',
    'speedCol' => 'งาน', 'speedRes' => 'Phai SQL',
    'speedMachine' => 'เครื่องที่วัด: Intel Core Ultra 7 155H, RAM 32 GB, NVMe SSD, Windows 11 ตัวเลขดิบ คำสั่งที่ใช้ และข้อจำกัดทั้งหมด อยู่ในเอกสารของโปรเจกต์ (docs/facts.md)',
    'speedPromise' => 'ข้อที่ยังไม่เร็วกว่า เราจะทำให้ดีขึ้น: RAM ที่ยังมากกว่า SQLite และ MySQL และ insert ก้อนใหญ่ผ่านเซิร์ฟเวอร์ที่ยังสูสีกับ MySQL ทุกครั้งที่ดีขึ้นจะวัดใหม่และขึ้นเว็บตามจริง',
    'aiH' => 'ข้อมูลของคุณ กับ AI ของคุณ', 'aiP' => 'Phai SQL คือส่วนค้นหาของ RAG: เก็บเอกสารและ vector ค้นตามความหมาย และคุมสิทธิ์ว่าใครค้นอะไรได้ ข้อมูลลับถูกบังก่อนถึงมือ AI ทุกครั้ง เมื่อทำงานคู่กับ Phai AI (กำลังสร้าง) จะได้ AI ที่ตอบจากข้อมูลของคุณเอง ทำงานบนเครื่องของคุณ ไม่ต้องส่งข้อมูลออกไปไหน',
    'learnH' => 'เรียน SQL กับ Phai', 'learnP' => 'คู่มือ SQL ภาษาไทยและอังกฤษ 36 บท ตั้งแต่ SELECT แรก จนถึง window function, trigger, JSON และภาษาไทย บนข้อมูลร้านค้าฝึกหัด ทุกตัวอย่างรันจริงและตรวจผลก่อนขึ้นเว็บ', 'learnBtn' => 'เปิดคู่มือ',
    'insH' => 'ติดตั้งเซิร์ฟเวอร์', 'insSub' => 'ไฟล์เดียว ไม่ต้องลงโปรแกรมอื่นเพิ่ม',
    'ins' => [
        'ดาวน์โหลดและแตกไฟล์ <code>' . $release['file'] . '</code> ได้ <code>phai-sql-server.exe</code>',
        'ตั้งรหัสผ่านครั้งแรก: <code>phai-sql-server.exe D:\\data --set-password admin</code>',
        'เปิดเซิร์ฟเวอร์: <code>phai-sql-server.exe D:\\data --listen 127.0.0.1:3306</code> แล้วต่อด้วย Phai Database Studio, phpMyAdmin หรือ PHP ได้เลย',
    ],
    'insNote' => 'แต่ละไฟล์ .phdb ในโฟลเดอร์คือหนึ่งฐานข้อมูล ค่าเริ่มต้นฟังเฉพาะเครื่องนี้ อย่าเปิดออกอินเทอร์เน็ต ถ้าให้เครื่องอื่นต่อให้ใช้ผ่าน VPN',
    'insLinuxH' => 'บน Linux', 'insLinux' => '<b>เลือกไฟล์ตามหน่วยประมวลผล</b> (ดูด้วยคำสั่ง <code>uname -m</code>): <code>x86_64</code> สำหรับคอมพิวเตอร์และเซิร์ฟเวอร์ทั่วไป, <code>aarch64</code> สำหรับ Raspberry Pi 4 / 5 และเซิร์ฟเวอร์ ARM ทั้งสองเป็นไฟล์เดียวที่รวมทุกอย่างไว้ในตัว (static) จึงใช้ได้กับ Linux ทุกค่าย Ubuntu, Debian, Alpine, Fedora และเครื่องรุ่นเก่า ไม่ต้องลงอะไรเพิ่ม<br>แตกไฟล์ <code>phai-sql-…-linux-x86_64.tar.gz</code> (หรือ <code>-aarch64</code>) แล้วสั่ง <code>sudo sh install.sh</code> ในโฟลเดอร์นั้น: วางโปรแกรม สร้างผู้ใช้ระบบ phai-sql ถามรหัสผ่านของ admin และลง service ของ systemd หรือ OpenRC (Alpine) ให้เริ่มเองตอนเปิดเครื่อง ข้อมูลอยู่ที่ <code>/var/lib/phai-sql</code> PHP บนเครื่องเดียวกันต่อทาง socket <code>/run/phai-sql/phai-sql.sock</code> ได้',
    'dlH' => 'ดาวน์โหลด', 'dlName' => 'Phai SQL เซิร์ฟเวอร์ สำหรับ Windows 64-bit',
    'dlNameLinux' => 'Phai SQL เซิร์ฟเวอร์ สำหรับ Linux 64-bit (x86_64)',
    'dlNameArm' => 'Phai SQL เซิร์ฟเวอร์ สำหรับ Linux ARM 64-bit (aarch64)', 'dlDescArm' => 'Raspberry Pi 4 / 5 และเซิร์ฟเวอร์ ARM ไฟล์เดียวไม่ต้องลงอะไรเพิ่ม ติดตั้งแบบเดียวกับ x86_64',
    'dlDescLinux' => 'รุ่นทดลอง: ไฟล์เดียว (static) สำหรับ Linux 64-bit มีตัวติดตั้งเป็น service ทดสอบแล้วบน Alpine (OpenRC) ส่วน systemd (Debian, Ubuntu, Fedora) ยังไม่ได้ทดสอบ มี TLS จากไฟล์ใบรับรอง PEM',
    'dlDesc' => $preview ? 'รุ่นทดลอง: ใช้กับข้อมูลทดสอบหรือข้อมูลที่สำรองไว้แล้ว รุ่น 1.0 จะมี Windows Service และโปรแกรม shell' : 'พร้อมใช้งาน',
    'dlMeta' => fn ($c) => 'ดาวน์โหลดแล้ว ' . number_format($c['downloads']) . ' ครั้ง · ' . $release['date'],
    'license' => 'ใบอนุญาตไผ่ 1.1 · Phai License 1.1: ใช้ฟรีทุกงาน ซอร์สโค้ดเปิดให้อ่านและเรียน ของที่สร้างด้วยมันขายได้ · การแก้ตัว Phai SQL แล้ว compile หรือแจกฉบับที่แก้ ต้องมีหนังสืออนุญาตที่ กีรติ กิจติคุณ ลงนาม ฉบับที่ไผ่ปล่อยเอง แจกต่อได้ฟรีโดยไม่แก้ · การเอาตัว Phai SQL ไปขายต้องมีหนังสืออนุญาตที่ กีรติ กิจติคุณ ลงนาม · ชื่อและโลโก้ Phai SQL เป็นของ Monrak Net',
    'quote' => 'เราได้เรียนรู้มากมายจากซอฟต์แวร์ของคนอื่น จึงให้ซอฟต์แวร์ตระกูลไผ่เป็นวิทยาทาน ใครก็ใช้ อ่าน และเรียนได้ ฟรี',
    'family' => 'ตระกูลไผ่',
    'suite' => [
        ['https://phai-studio.monrak.net/', 'Phai Studio', 'เขียนโปรแกรม Windows ด้วย Rust ออกแบบหน้าจอแบบลากวาง', 'phai-studio.svg'],
        ['https://phai-dbstudio.monrak.net/', 'Phai Database Studio', 'ดูแลฐานข้อมูลทั้งไฟล์และเซิร์ฟเวอร์ หน้าจอภาษาไทย', 'phai-dbstudio.png'],
        ['https://phai-os.monrak.net/', 'ระบบปฏิบัติการไผ่ · Phai OS', 'ระบบปฏิบัติการของไผ่ Phai Server และ Phai Desktop เขียนด้วย Rust ทำงานได้โดยไม่ต้องต่อเน็ต', 'phai-os.svg'],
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
    'title' => 'ฐานข้อมูลไผ่ · Phai SQL — the Phai family\'s database, in Rust: SQLite files, encryption, safe for AI, free',
    'desc' => 'Phai SQL, a database written in Rust: it reads and writes SQLite files both ways, encrypts them, lets an AI read without seeing private data, serves programs that speak MySQL\'s protocol, sorts Thai in dictionary order, with a 36-chapter SQL guide in Thai and English.',
    'tag' => 'A gift of knowledge · Free · Thai first',
    'h1' => 'The Phai family\'s database <em>on your own machine, your data your own</em>',
    'lead' => 'Phai SQL is written in Rust from the ground up. It reads and writes SQLite files both ways, encrypts them, lets an AI use your data without seeing ID numbers, phone numbers or salaries, and runs as a server for the office\'s programs. No cloud service needed. Measured: faster than SQLite, written in C, and than MySQL in most tasks.',
    'btnDownload' => 'Download the server', 'btnLearn' => 'Learn SQL with Phai',
    'statTests' => 'SQL test suite', 'statOs' => 'Runs on', 'statVersion' => 'Version', 'cta' => 'Download',
    'featH' => 'What it does', 'featSub' => 'Each checked statement by statement to give the same results, error messages and file as the reference',
    'feat' => [
        ['ti-database', 'Files anyone can open', 'Data kept in standard SQLite files: other programs open Phai SQL\'s files, and Phai SQL opens theirs'],
        ['ti-code', 'Full SQL', 'Every kind of JOIN, subqueries, WITH and WITH RECURSIVE, window functions, UPSERT, RETURNING, views, triggers, JSON and JSON5, date functions'],
        ['ti-lock', 'Encrypted files', 'AES-256 and HMAC-SHA512 in SQLCipher 4\'s format; a password for each person, a recovery key, re-keying'],
        ['ti-robot', 'Safe for AI', 'An AI only reads; private columns come masked (081*****78) and can\'t be used to guess; row and time limits; every statement logged'],
        ['ti-vector', 'Vectors for AI', 'Embeddings in ordinary tables, nearest-meaning search, and the way to RAG with Phai AI'],
        ['ti-language', 'Thai', 'COLLATE THAI: Thai dictionary order (a leading vowel sorts by the consonant after it); a Thai guide and messages'],
        ['ti-server', 'A server', 'Speaks MySQL\'s protocol: phpMyAdmin, PHP (mysqli, PDO), mysql and mysqldump work; users and rights; TLS'],
        ['ti-git-merge', 'One file, many users', 'Transactions, savepoints, rollback-journal and WAL modes, many readers at once, the file shared with other programs through the same locks'],
        ['ti-brand-rust', 'All Rust', 'Written from the specifications, wrapping nobody\'s code; cryptography from RustCrypto; a library in Rust programs or a server'],
    ],
    'newsH' => 'What\'s new', 'newsSub' => 'Phai SQL\'s latest work, each piece tested, each number measured',
    'newsMore' => 'Everything in the CHANGELOG on GitHub',
    'news' => [
        ['ti-certificate', '16 Dec 2026', 'The engine\'s and the server\'s certificates', 'Runnable evidence for each line: SQLite\'s file format, sqllogictest 622 of 622, SQLCipher 4, a power cut at every write, fuzzing, and 13 of SQLite\'s 15 limits answered in its own words. The server checked with real MySQL clients and fuzzed before and after login'],
        ['ti-files', '16 Dec 2026', 'ATTACH DATABASE', 'Up to 10 other database files; their tables, indexes, views and triggers read and written. One transaction changes one file; a second is refused clearly'],
        ['ti-users', '16 Dec 2026', 'Fair turns', 'Writers on one file in one program take turns in the order they came; waiting readers join the same line; nobody waits unduly'],
        ['ti-shield-check', '16 Dec 2026', 'Sturdier', 'Deep statements on a small stack never crash, a damaged file fuzzing found no longer grows the file, a full disk mid-commit puts the file back, DECIMAL and b\'0101\' as MySQL has them, Phai ERP\'s 14 suites pass'],
        ['ti-database-import', '6 Dec 2026', 'Import a MySQL / MariaDB script', 'A .sql from mysqldump or phpMyAdmin straight into Phai SQL, with phai-sql-server --import or a button in Phai Database Studio; all of it or nothing. Tested on Phai ERP: 125 tables, 8,957 rows, every one the same. A MySQL script converted to Phai SQL\'s SQL too'],
        ['ti-building-store', '6 Dec 2026', 'Phai ERP on Phai SQL: a first step', 'Installed through the ERP\'s real installer; its suites for installing, master data and inventory pass in full; purchasing, sales, production and accounting nearly all'],
        ['ti-sql', '6 Dec 2026', 'More of MySQL\'s SQL', 'Date functions (81 answers, all the same as MySQL 8.0.27\'s), ON UPDATE CURRENT_TIMESTAMP, UPDATE ... JOIN, SELECT ... FOR UPDATE, DROP DATABASE, and the server\'s time zone with --time-zone +07:00'],
        ['ti-brand-rust', '5 Dec 2026', 'Rust faster than C: measured again', 'Against SQLite (written in C) it wins 8 of 9 tasks; single-row commits, 1.3× slower before, are now even. Through the server, single-row commits beat MySQL in every round'],
        ['ti-restore', '5 Dec 2026', 'Restore a backup while the file is open', 'restore_from writes a backup over a database other programs have open, as one transaction, as SQLite\'s backup API does: everyone sees the old or the new, never half; a power cut leaves one or the other. Phai Database Studio uses it'],
        ['ti-app-window', '4 Dec 2026', 'Every Phai Studio program runs on Phai SQL', 'Programs made with Phai Studio open their database files with Phai SQL by default: no C SQLite inside, and a password encrypts the file'],
        ['ti-brand-ubuntu', '4 Dec 2026', 'Phai SQL on Linux', 'One file for 64-bit Linux with an installer as a service (OpenRC, systemd); tested on Alpine with PHP, encrypted databases and a reboot'],
        ['ti-certificate', '4 Dec 2026', 'TLS in Rust all through', 'PEM certificate files (Let\'s Encrypt\'s, say) on every system, with rustls and RustCrypto, no OpenSSL; tested with mysql and PHP, TLS 1.3 and 1.2'],
        ['ti-lock', '4 Dec 2026', 'The server opens encrypted databases', 'PHAI CREATE DATABASE ... ENCRYPTED and UNLOCK from any MySQL program, on Windows and Linux; an owner\'s only; no password in the log (REMEMBER KEY on Windows only)'],
        ['ti-shield-check', '4 Dec 2026', 'Proved: nothing leaks to the disk', 'Tests look for the secret text in the file, the journal and the temporary files while the work runs, and find none'],
        ['ti-bug-off', '3 Dec 2026', 'A damaged file doesn\'t crash it', 'Two kinds of damaged file that fuzzing found are refused as damaged instead of crashing'],
        ['ti-school', '2 Dec 2026', 'Learn SQL with Phai', 'A 36-chapter guide in Thai and English, every example run on Phai SQL and SQLite'],
    ],
    'secH' => 'Stolen, and still unreadable', 'secNav' => 'Security',
    'secSub' => 'A file Phai SQL encrypts shows nothing without its password: not the data, not even the names of its tables. The whole file is random bytes.',
    'sec' => [
        ['ti-eye-off', 'Not even the table names', 'Every page of the file is encrypted with AES-256, its header and structure too. Other database programs say it is "not a database".'],
        ['ti-key', 'One wrong character, no entry', 'The key comes from the password through PBKDF2-HMAC-SHA512, 256,000 rounds, so guessing passwords one by one is slow on purpose.'],
        ['ti-fingerprint', 'One changed bit is caught', 'Every page carries an HMAC-SHA512, checked before it is read. A changed page is refused, never read as wrong data.'],
        ['ti-files', 'Nothing leaks beside it', 'The journal, the WAL and the temporary files of a big sort are encrypted too. The data never lies on disk as readable text.'],
        ['ti-users', 'A password for each person', 'Each person has their own password, added or removed on their own; a recovery key to print and keep; or the Windows account instead of typing one.'],
        ['ti-test-pipe', 'Proved by tests', 'Tests search every file that reaches the disk for the secret text, while the work is still running, and files open in SQLCipher 4 both ways.'],
    ],
    'secNote' => 'Good to know: encryption is turned on per file (a file without a password is a plain SQLite file). It works in Rust programs, in Phai Database Studio, and through the server on Windows and Linux (the PHAI statements; REMEMBER KEY, the server opening it by itself, on Windows only). · Forget the password without a recovery key and nobody can open the file, not even us. · The file\'s size still shows roughly how much it holds. · Encryption protects a file that is taken away, not a computer while the database is open on it.',
    'proofH' => 'How correct it is', 'proofSub' => 'Every number measured, with its source and limits in the project\'s documents',
    'proof' => [
        ['622 / 622', 'files of the standard SQL test suite pass: 5,729,093 queries and 210,786 statements, 0 wrong (last run 16 December 2026)'],
        ['Power cut at any moment', 'a cut simulated at every step of a commit (half-written pages too), plain, WAL and encrypted: the file is always as before or after'],
        ['A damaged file is no crash', 'fuzzed with random bytes: a damaged file gets the answer "damaged", never a hang or a crash'],
    ],
    'speedH' => 'Rust faster than C', 'speedSub' => 'Phai SQL is written in Rust. Measured against SQLite, written in C, and MySQL, written in C++, on one machine, every engine set up alike: where Phai SQL is faster and where it is not yet',
    'speedCol' => 'Task', 'speedRes' => 'Phai SQL',
    'speedMachine' => 'The machine: Intel Core Ultra 7 155H, 32 GB RAM, NVMe SSD, Windows 11. The raw numbers, the commands and every limit are in the project\'s documents (docs/facts.md).',
    'speedPromise' => 'Where it is not ahead yet, we will make it better: RAM, still above SQLite\'s and MySQL\'s, and a big insert through the server, still close to MySQL\'s. Each time it improves, it is measured again and shown here as it is.',
    'aiH' => 'Your data, your AI', 'aiP' => 'Phai SQL is the retrieval half of RAG: it keeps the documents and vectors, searches by meaning, and decides who may find what; private data is masked before any AI sees it. Paired with Phai AI (in the making), you get an AI that answers from your own data, on your own machine, with nothing sent away.',
    'learnH' => 'Learn SQL with Phai', 'learnP' => 'An SQL guide in Thai and English, 36 chapters from the first SELECT to window functions, triggers, JSON and Thai text, on a practice shop. Every example is run and its result checked before the site is built.', 'learnBtn' => 'Open the guide',
    'insH' => 'Installing the server', 'insSub' => 'One file, nothing else to install',
    'ins' => [
        'Download and unpack <code>' . $release['file'] . '</code>: you get <code>phai-sql-server.exe</code>',
        'Set a password the first time: <code>phai-sql-server.exe D:\\data --set-password admin</code>',
        'Start it: <code>phai-sql-server.exe D:\\data --listen 127.0.0.1:3306</code>, then connect with Phai Database Studio, phpMyAdmin or PHP',
    ],
    'insNote' => 'Each .phdb file in the folder is one database. By default it listens on this machine only; never open it to the internet, use a VPN for other machines.',
    'insLinuxH' => 'On Linux', 'insLinux' => '<b>Choose the file by processor</b> (the command <code>uname -m</code> says it): <code>x86_64</code> for ordinary computers and servers, <code>aarch64</code> for Raspberry Pi 4 / 5 and ARM servers. Each is one file with everything inside (static), so it runs on every Linux: Ubuntu, Debian, Alpine, Fedora and older machines, nothing else to install.<br>Unpack <code>phai-sql-…-linux-x86_64.tar.gz</code> (or <code>-aarch64</code>) and run <code>sudo sh install.sh</code> in its folder: it puts the program in place, makes a system user phai-sql, asks for admin\'s password and installs a systemd or OpenRC (Alpine) service that starts with the computer. The data is in <code>/var/lib/phai-sql</code>; PHP on the same computer connects through the socket <code>/run/phai-sql/phai-sql.sock</code>.',
    'dlH' => 'Download', 'dlName' => 'Phai SQL server for 64-bit Windows',
    'dlNameLinux' => 'Phai SQL server for 64-bit Linux (x86_64)',
    'dlNameArm' => 'Phai SQL server for 64-bit ARM Linux (aarch64)', 'dlDescArm' => 'Raspberry Pi 4 / 5 and ARM servers; one file, nothing else to install, set up as on x86_64',
    'dlDescLinux' => 'A preview: one static file for 64-bit Linux, with an installer as a service. Tested on Alpine (OpenRC); systemd (Debian, Ubuntu, Fedora) not tested yet. TLS from PEM certificate files.',
    'dlDesc' => $preview ? 'A preview: for test data, or data you have backed up. 1.0 brings a Windows service and a shell program.' : 'Ready for use',
    'dlMeta' => fn ($c) => number_format($c['downloads']) . ' downloads · ' . $release['date'],
    'license' => 'Phai License 1.1: free for any work, the source open to read and to learn from, what you make with it is yours to sell · Changing Phai SQL and compiling or giving out the changed version needs a licence signed by Kirati Kittikhun; Phai\'s own releases may be passed on free, unchanged · Selling Phai SQL itself needs a licence signed by Kirati Kittikhun · The Phai SQL name and logo are Monrak Net\'s',
    'quote' => 'We have learned a great deal from other people\'s software, so we give the Phai family of software to everyone as a gift of knowledge: anyone may use it, read it and learn from it, free.',
    'family' => 'The Phai family',
    'suite' => [
        ['https://phai-studio.monrak.net/', 'Phai Studio', 'Build Windows programs in Rust, screens designed by drag and drop', 'phai-studio.svg'],
        ['https://phai-dbstudio.monrak.net/', 'Phai Database Studio', 'Care for databases, files and servers, in Thai', 'phai-dbstudio.png'],
        ['https://phai-os.monrak.net/', 'Phai OS', 'Phai\'s own operating system, Phai Server and Phai Desktop, written in Rust; works with no internet', 'phai-os.svg'],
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

// Speed against SQLite and MySQL (docs/facts.md): the 100,000-row work and the server measured 2026-12-05
// afternoon on a quiet machine (docs/bench-logs/2026-12-05); 10 million rows 2026-12-03 night (docs/bench-logs/2026-12-03-night).
// The owner (2026-12-05): say Rust is faster than C, with the facts.
// The owner (2026-12-02): show them by name; where Phai SQL is slower, say it will be made better.
// Each row: label (th, en), Phai SQL, the other, verdict kind, factor.
$speed = [
    [
        'h' => ['Phai SQL กับ SQLite 3.54.1: งานเดียวกัน 100,000 แถว', 'Phai SQL and SQLite 3.54.1: the same work on 100,000 rows'],
        'cond' => ['ในโปรแกรมเดียวกัน โหมด WAL ทั้งคู่ วินาที (ค่าดีที่สุดของแต่ละฝั่ง สลับกัน 3 คู่) วัด 5 ธ.ค. 2569', 'In one program, WAL mode each, seconds (best of each side, 3 pairs taken by turns), measured 5 December 2026'],
        'other' => 'SQLite', 'unit' => 's',
        'rows' => [
            [['insert ใน transaction เดียว', 'Insert in one transaction'], '0.160', '0.201', 'win', '1.3'],
            [['commit ทีละแถว 500 ครั้ง', '500 single-row commits'], '0.055', '0.053', 'even', ''],
            [['ค้นด้วย id 20,000 ครั้ง', '20,000 lookups by id'], '0.059', '0.068', 'win', '1.2'],
            [['ค้นผ่าน index 5,000 ครั้ง', '5,000 lookups by index'], '0.022', '0.042', 'win', '1.9'],
            [['count, sum, avg ×5', 'count, sum, avg ×5'], '0.019', '0.037', 'win', '1.9'],
            [['GROUP BY ×5', 'GROUP BY ×5'], '0.075', '0.220', 'win', '2.9'],
            [['อ่านทุกแถว', 'Read every row'], '0.029', '0.039', 'win', '1.3'],
            [['UPDATE ทุกแถว', 'UPDATE every row'], '0.032', '0.035', 'win', '1.1'],
            [['DELETE ครึ่งตาราง', 'DELETE half'], '0.060', '0.208', 'win', '3.5'],
            [['หน่วยความจำสูงสุด (MB)', 'Peak memory (MB)'], '38.8', '31.3', 'more%', '24'],
        ],
    ],
    [
        'h' => ['Phai SQL กับ SQLite 3.54.1: อ่านตาราง 10 ล้านแถว', 'Phai SQL and SQLite 3.54.1: reading a 10-million-row table'],
        'cond' => ['ไฟล์เดียวกัน, page cache 8 MB ทั้งคู่, มิลลิวินาที (ค่าดีที่สุดจาก 3 รอบ วัด 2 ครั้ง) วัด 3 ธ.ค. 2569', 'The same file, an 8 MB page cache each, milliseconds (best of 3, measured twice), measured 3 December 2026'],
        'other' => 'SQLite', 'unit' => 'ms',
        'rows' => [
            [['ค้นด้วย id', 'Look up by id'], '0.03', '0.08', 'win', '2.5–2.7'],
            [['ค้นด้วยชื่อ (index)', 'Look up by an indexed name'], '0.04', '0.08', 'win', '2–2.5'],
            [['ช่วงของชื่อ (index range)', 'A range of names (index range)'], '0.43', '7.22', 'win', '17'],
            [['หน้าจอแรก 50 แถว', 'The first screen of 50'], '0.09', '0.25', 'win', '2.8–2.9'],
            [['กระโดดไปกลางตาราง', 'Jump to the middle'], '0.10', '0.28', 'win', '2.1–2.8'],
            [['count(*) ทั้งตาราง', 'count(*) of the whole table'], '80', '244', 'win', '3.1–3.4'],
            [['sum และ avg ทั้งตาราง', 'sum and avg over all'], '724', '1,187', 'win', '1.6–1.8'],
            [['กรองโดยไม่มี index', 'A filter with no index'], '719', '1,271', 'win', '1.6–1.8'],
            [['group by เดือน', 'Group by month'], '2,924', '11,094', 'win', '3.8'],
            [['เรียงโดยไม่มี index (10 แถวแรก)', 'Sort with no index (top 10)'], '682', '1,452', 'win', '2.1'],
        ],
    ],
    [
        'h' => ['Phai SQL กับ SQLite 3.54.1: เขียน 10 ล้านแถว', 'Phai SQL and SQLite 3.54.1: writing 10 million rows'],
        'cond' => ['cache 8 MB ทั้งคู่, บันทึกลงดิสก์ทุก commit, วินาที (ค่าดีที่สุดจาก 2 คู่ ผลเทียบเป็นช่วงของแต่ละคู่) วัด 3 ธ.ค. 2569', 'An 8 MB cache each, every commit flushed to disk, seconds (best of 2 pairs; the comparison is the range over the pairs), measured 3 December 2026'],
        'other' => 'SQLite', 'unit' => 's',
        'rows' => [
            [['insert 10 ล้านแถว', 'Insert 10 million rows'], '209.8', '251.0', 'win', '1.2–1.4'],
            [['UPDATE หนึ่งในสิบ', 'UPDATE a tenth'], '18.7', '44.2', 'win', '2.3–2.4'],
            [['DELETE หนึ่งในสิบ', 'DELETE a tenth'], '8.5', '30.1', 'win', '3.5–4.3'],
            [['RAM สูงสุด (MB)', 'Peak RAM (MB)'], '26', '16–20', 'more', '1.3–1.6'],
        ],
    ],
    [
        'h' => ['Phai SQL Server กับ MySQL 8.0: ผ่านเครือข่ายจาก PHP', 'Phai SQL Server and MySQL 8.0: over the network from PHP'],
        'cond' => ['PHP 8.2 mysqli ผ่าน TCP, 100,000 แถว, MySQL ใช้ค่าปกติ (buffer pool 128 MB, flush ทุก commit), วินาที (ค่าดีที่สุดจาก 3 รอบ ผลเทียบเป็นช่วงของแต่ละรอบ) วัด 5 ธ.ค. 2569', 'PHP 8.2 mysqli over TCP, 100,000 rows, MySQL as it comes (128 MB buffer pool, every commit flushed), seconds (best of 3 rounds; the comparison is the range over the rounds), measured 5 December 2026'],
        'other' => 'MySQL', 'unit' => 's',
        'rows' => [
            [['insert ใน transaction เดียว', 'Insert in one transaction'], '10.59', '9.92', 'even', ''],
            [['commit ทีละแถว 500 ครั้ง', '500 single-row commits'], '0.156', '0.173', 'win', '1.1–1.4'],
            [['ค้นด้วย id 20,000 ครั้ง', '20,000 lookups by id'], '1.53', '2.13', 'win', '1.1–2.0'],
            [['ค้นผ่าน index 5,000 ครั้ง', '5,000 lookups by index'], '0.355', '0.637', 'win', '1.2–2.4'],
            [['count, sum, avg ×5', 'count, sum, avg ×5'], '0.023', '0.091', 'win', '3.8–4.2'],
            [['GROUP BY ×5', 'GROUP BY ×5'], '0.088', '0.255', 'win', '2.3–3.1'],
            [['อ่านทุกแถว', 'Read every row'], '0.082', '0.104', 'win', '1.0–1.3'],
            [['UPDATE ทุกแถว', 'UPDATE every row'], '0.040', '0.216', 'win', '5.4–7.4'],
            [['DELETE ครึ่งตาราง', 'DELETE half'], '0.132', '0.229', 'win', '1.5–1.8'],
            [['หน่วยความจำสูงสุด (MB)', 'Peak memory (MB)'], '26.5', '24.9', 'more%', '6'],
        ],
    ],
];
$verdict = function (string $kind, string $x) use ($th): string {
    $t = match ($kind) {
        'win' => $th ? "เร็วกว่า $x เท่า" : "{$x}× faster",
        'lose' => $th ? "ช้ากว่า $x เท่า" : "{$x}× slower",
        'lose%' => $th ? "ช้ากว่า $x%" : "{$x}% slower",
        'more' => $th ? "มากกว่า $x เท่า" : "{$x}× more",
        'more%' => $th ? "มากกว่า $x%" : "{$x}% more",
        'less%' => $th ? "น้อยกว่า $x%" : "{$x}% less",
        default => $th ? 'พอๆ กัน' : 'about even',
    };
    $c = match ($kind) { 'win', 'less%' => 'win', 'lose', 'lose%', 'more', 'more%' => 'lose', default => 'even' };
    return '<span class="' . $c . '">' . e($t) . '</span>';
};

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
    <meta property="og:title" content="Phai SQL">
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
        <a class="brand" href="<?= $B ?>"><img src="<?= v('logo.png') ?>" alt="" width="34" height="34"><span><small>MONRAK</small><b>ฐานข้อมูลไผ่</b><small>PHAI SQL</small></span></a>
        <nav class="nav">
            <a class="hide-sm" href="#features"><i class="ti ti-sparkles"></i> <?= e($T['featH']) ?></a>
            <a class="hide-sm" href="#secure"><i class="ti ti-lock"></i> <?= e($T['secNav']) ?></a>
            <a class="hide-sm" href="#proof"><i class="ti ti-shield-check"></i> <?= e($T['proofH']) ?></a>
            <a class="hide-sm" href="#speed"><i class="ti ti-gauge"></i> <?= e($T['speedH']) ?></a>
            <a class="hide-sm hide-md" href="<?= $learn ?>"><i class="ti ti-school"></i> <?= e($T['learnH']) ?></a>
            <a class="hide-sm hide-md" href="#install"><i class="ti ti-package"></i> <?= e($T['insH']) ?></a>
            <a class="gh hide-sm" href="https://github.com/kirati-ai/phai-sql" title="<?= $th ? 'ซอร์สโค้ดบน GitHub' : 'Source code on GitHub' ?>"><i class="ti ti-brand-github"></i> GitHub</a>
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
                <a class="btn btn-ghost" href="https://github.com/kirati-ai/phai-sql" rel="noopener"><i class="ti ti-brand-github"></i> GitHub</a>
            </div>
            <div class="stats">
                <div><small><?= e($T['statTests']) ?></small><b>622 / 622</b></div>
                <div><small><?= e($T['statOs']) ?></small><b><?= $linux ? 'Windows · Linux' : 'Windows' ?></b></div>
                <div><small><?= e($T['statVersion']) ?></small><b><?= e($release['version']) ?><?= $preview ? ($th ? ' ทดลอง' : ' preview') : '' ?></b></div>
            </div>
        </div>
        <div class="hero-art" aria-hidden="true"><img src="<?= v('logo.png') ?>" alt="" width="300" height="300"></div>
    </div>
</section>

<section id="news" class="section">
    <div class="wrap">
        <span class="label">What's new</span>
        <h2><?= e($T['newsH']) ?></h2>
        <p class="sub"><?= e($T['newsSub']) ?></p>
        <div class="grid g3">
            <?php foreach ($T['news'] as [$icon, $date, $h, $p]): ?>
                <article class="card"><div class="icon"><i class="ti <?= $icon ?>"></i></div><span class="label"><?= e($date) ?></span><h3><?= e($h) ?></h3><p><?= e($p) ?></p></article>
            <?php endforeach ?>
        </div>
        <p class="note mt"><i class="ti ti-list-details"></i> <a href="https://github.com/kirati-ai/phai-sql/blob/main/CHANGELOG.md" rel="noopener"><?= e($T['newsMore']) ?></a></p>
    </div>
</section>

<section id="secure" class="section tint">
    <div class="wrap">
        <span class="label">Security</span>
        <h2><?= e($T['secH']) ?></h2>
        <p class="sub"><?= e($T['secSub']) ?></p>
        <div class="grid g3">
            <?php foreach ($T['sec'] as $i => [$icon, $h, $p]): ?>
                <article class="card<?= $i === 0 ? ' main' : '' ?>"><div class="icon"><i class="ti <?= $icon ?>"></i></div><h3><?= e($h) ?></h3><p><?= e($p) ?></p></article>
            <?php endforeach ?>
        </div>
        <p class="note mt"><i class="ti ti-info-circle"></i> <?= e($T['secNote']) ?></p>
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

<section id="speed" class="section tint">
    <div class="wrap">
        <span class="label">Speed</span>
        <h2><?= e($T['speedH']) ?></h2>
        <p class="sub"><?= e($T['speedSub']) ?></p>
        <div class="speed">
            <?php foreach ($speed as $tb): ?>
            <article class="card">
                <h3><?= e($tb['h'][$th ? 0 : 1]) ?></h3>
                <p class="cond"><?= e($tb['cond'][$th ? 0 : 1]) ?></p>
                <table>
                    <thead><tr><th><?= e($T['speedCol']) ?></th><th><?= e($T['speedRes']) ?></th><th><?= e($tb['other']) ?></th><th></th></tr></thead>
                    <tbody>
                    <?php foreach ($tb['rows'] as [$label, $ours, $theirs, $kind, $x]): ?>
                        <tr><td><?= e($label[$th ? 0 : 1]) ?></td><td class="us"><?= e($ours) ?></td><td><?= e($theirs) ?></td><td><?= $verdict($kind, $x) ?></td></tr>
                    <?php endforeach ?>
                    </tbody>
                </table>
            </article>
            <?php endforeach ?>
        </div>
        <p class="speed-promise"><i class="ti ti-trending-up"></i><span><?= e($T['speedPromise']) ?></span></p>
        <p class="note mt"><i class="ti ti-cpu"></i> <?= e($T['speedMachine']) ?></p>
    </div>
</section>

<section id="ai" class="section">
    <div class="wrap">
        <span class="label">AI</span>
        <h2><?= e($T['aiH']) ?></h2>
        <p class="sub"><?= e($T['aiP']) ?></p>
    </div>
</section>

<section id="learn" class="section tint">
    <div class="wrap">
        <span class="label">Guide</span>
        <h2><?= e($T['learnH']) ?></h2>
        <p class="sub"><?= e($T['learnP']) ?></p>
        <p><a class="btn btn-ghost" href="<?= $learn ?>"><i class="ti ti-book"></i> <?= e($T['learnBtn']) ?></a></p>
    </div>
</section>

<section id="install" class="section">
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
        <?php if ($linux): ?>
        <h3 class="mt"><i class="ti ti-brand-ubuntu"></i> <?= e($T['insLinuxH']) ?></h3>
        <p><?= $T['insLinux'] ?></p>
        <?php endif ?>
    </div>
</section>

<section id="download" class="section tint">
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
        <?php if ($linux): ?>
        <div class="card main file mt">
            <div>
                <h3><?= e($T['dlNameLinux']) ?></h3>
                <p><?= e($T['dlDescLinux']) ?></p>
                <details><summary><code><?= e($linux['file']) ?></code></summary><small>SHA-256 <code class="sha"><?= e($linux['sha256']) ?></code></small></details>
            </div>
            <a class="btn btn-primary" href="<?= $B ?>download/linux" rel="nofollow"><i class="ti ti-download"></i> <?= number_format($linux['size'] / 1048576, 1) ?> MB</a>
        </div>
        <?php endif ?>
        <?php if ($arm): ?>
        <div class="card main file mt">
            <div>
                <h3><?= e($T['dlNameArm']) ?></h3>
                <p><?= e($T['dlDescArm']) ?></p>
                <details><summary><code><?= e($arm['file']) ?></code></summary><small>SHA-256 <code class="sha"><?= e($arm['sha256']) ?></code></small></details>
            </div>
            <a class="btn btn-primary" href="<?= $B ?>download/linux-arm64" rel="nofollow"><i class="ti ti-download"></i> <?= number_format($arm['size'] / 1048576, 1) ?> MB</a>
        </div>
        <?php endif ?>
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
        <p class="copy">© 2026 <a href="https://www.monrak.net/">Monrak Net</a> · <a href="https://github.com/kirati-ai/phai-sql"><i class="ti ti-brand-github"></i> <?= $th ? 'ซอร์สโค้ดบน GitHub' : 'Source on GitHub' ?></a> · <?= $th ? 'ทำด้วยความรักในอินเทอร์เน็ต' : 'made with a love of the internet' ?></p>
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
