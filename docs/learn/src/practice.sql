CREATE TABLE category (
  id   INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE
);
CREATE TABLE product (
  id          INTEGER PRIMARY KEY,
  name        TEXT NOT NULL,
  category_id INTEGER REFERENCES category(id),
  price       REAL NOT NULL,
  stock       INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE customer (
  id     INTEGER PRIMARY KEY,
  name   TEXT NOT NULL,
  city   TEXT,
  phone  TEXT,
  joined TEXT
);
CREATE TABLE orders (
  id          INTEGER PRIMARY KEY,
  customer_id INTEGER NOT NULL REFERENCES customer(id),
  ordered     TEXT NOT NULL,
  status      TEXT NOT NULL
);
CREATE TABLE order_item (
  order_id   INTEGER NOT NULL REFERENCES orders(id),
  product_id INTEGER NOT NULL REFERENCES product(id),
  qty        INTEGER NOT NULL,
  price      REAL NOT NULL,
  PRIMARY KEY (order_id, product_id)
);
INSERT INTO category (id, name) VALUES (1, 'Drinks'), (2, 'Bakery'), (3, 'Snacks'), (4, 'Stationery');
INSERT INTO product (id, name, category_id, price, stock) VALUES
  (1, 'Coffee', 1, 55, 120), (2, 'Green Tea', 1, 45, 80), (3, 'Orange Juice', 1, 40, 0),
  (4, 'Croissant', 2, 35, 30), (5, 'Banana Bread', 2, 60, 12), (6, 'Cheesecake', 2, 120, 8),
  (7, 'Potato Chips', 3, 25, 200), (8, 'Dried Mango', 3, 90, 45), (9, 'Cashew Nuts', 3, 150, 20),
  (10, 'Notebook', 4, 30, 75), (11, 'Pen', 4, 15, 300), (12, 'Highlighter', 4, 25, 0);
INSERT INTO customer (id, name, city, phone, joined) VALUES
  (1, 'Somchai Jaidee', 'Bangkok', '081-234-5678', '2025-01-15'),
  (2, 'Malee Srisuk', 'Chiang Mai', '089-111-2222', '2025-03-02'),
  (3, 'Anan Wongsa', 'Bangkok', NULL, '2025-04-20'),
  (4, 'Pim Chaiya', 'Phuket', '086-555-0101', '2025-06-11'),
  (5, 'Narin Thongdee', 'Khon Kaen', '082-777-8888', '2025-08-30'),
  (6, 'Kanya Boonmee', 'Chiang Mai', '084-246-1357', '2025-10-05'),
  (7, 'Wichai Saelim', 'Bangkok', '083-999-0000', '2026-01-09'),
  (8, 'Siriporn Kaewdee', 'Phuket', NULL, '2026-02-14'),
  (9, 'Tawan Rungruang', 'Khon Kaen', '085-123-4567', '2026-05-21'),
  (10, 'Lalita Meesuk', 'Bangkok', '087-654-3210', '2026-08-03');
INSERT INTO orders (id, customer_id, ordered, status) VALUES
  (1, 1, '2026-09-02', 'paid'), (2, 2, '2026-09-05', 'shipped'), (3, 1, '2026-09-12', 'shipped'),
  (4, 3, '2026-09-20', 'paid'), (5, 4, '2026-10-01', 'cancelled'), (6, 5, '2026-10-03', 'shipped'),
  (7, 2, '2026-10-10', 'paid'), (8, 6, '2026-10-15', 'shipped'), (9, 7, '2026-10-22', 'paid'),
  (10, 1, '2026-10-28', 'paid'), (11, 8, '2026-11-02', 'shipped'), (12, 4, '2026-11-05', 'paid'),
  (13, 6, '2026-11-11', 'paid'), (14, 3, '2026-11-18', 'cancelled'), (15, 7, '2026-11-25', 'paid');
INSERT INTO order_item (order_id, product_id, qty, price) VALUES
  (1, 1, 2, 55), (1, 4, 2, 35),
  (2, 8, 1, 90), (2, 7, 3, 25),
  (3, 6, 1, 120), (3, 1, 1, 55),
  (4, 10, 5, 30), (4, 11, 10, 15),
  (5, 9, 1, 150),
  (6, 2, 4, 45), (6, 5, 1, 60), (6, 7, 2, 25),
  (7, 1, 1, 55), (7, 8, 2, 90),
  (8, 11, 20, 15), (8, 10, 3, 30),
  (9, 6, 2, 120), (9, 4, 4, 35), (9, 1, 2, 55),
  (10, 2, 1, 45),
  (11, 7, 6, 25), (11, 9, 1, 150),
  (12, 5, 2, 60), (12, 1, 1, 55),
  (13, 8, 1, 90),
  (14, 3, 2, 40),
  (15, 10, 10, 30), (15, 11, 5, 15);
