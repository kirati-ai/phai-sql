"""Takes the guide's pictures of Phai Database Studio's windows in English and Thai, on the
practice data, and shrinks them for the repository (guide/*-en.png, *-th.png). Run it after
`cargo build`; it needs Pillow. The Lessons window's own pictures come from selftest
`lessons_picture` (HANDOFF.md says how)."""
import os
import re
import shutil
import sqlite3
import subprocess
import sys

from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WORK = os.path.join(os.environ.get('TEMP', '.'), 'phai-dbstudio-guide-pictures')
src = open(os.path.join(ROOT, 'src', 'lessons.rs'), encoding='utf-8').read()
sql = re.search(r'pub const PRACTICE_SQL: &str = r#"(.*?)"#;', src, re.S).group(1)

shutil.rmtree(WORK, ignore_errors=True)
os.makedirs(WORK)
for lang in ['en', 'th']:
    settings = os.path.join(WORK, 'settings-' + lang)
    os.makedirs(settings)
    db = os.path.join(WORK, 'practice-' + lang, 'practice.phdb')
    os.makedirs(os.path.dirname(db))
    c = sqlite3.connect(db)
    c.executescript(sql)
    c.commit()
    c.close()
    env = dict(os.environ, PHAI_DBSTUDIO_SETTINGS=settings, PHAI_SELFTEST_SHOT_DIR=WORK)
    args = [os.path.join(ROOT, 'target', 'debug', 'phai-dbstudio.exe'), db, '--select', 'product', '--selftest', 'guide_pictures']
    if lang == 'th':
        args.insert(2, '--thai')
    r = subprocess.run(args, env=env, capture_output=True, text=True, timeout=180)
    print(lang, r.returncode, r.stderr.strip())
    if r.returncode != 0 or 'done' not in r.stderr:
        sys.exit(1)

for f in sorted(os.listdir(WORK)):
    if not f.endswith('.png'):
        continue
    im = Image.open(os.path.join(WORK, f)).convert('RGB')
    w, h = im.size
    if w > 1100:
        im = im.resize((1100, int(h * 1100 / w)), Image.LANCZOS)
    out = os.path.join(ROOT, 'guide', f)
    im.save(out, optimize=True)
    print(f, im.size, os.path.getsize(out))
