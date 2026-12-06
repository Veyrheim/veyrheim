-- Idempotent seed dataset for Korsholm Atelier ready-to-wear storefront.
-- Sandbox credentials:
--   Admin:    admin@korsholm.studio        / KorsholmAdmin2026!
--   Customer: claire.lindqvist@example.com / KorsholmCustomer2026!

-- 1. Accounts (real Argon2id PHC hashes)
INSERT OR IGNORE INTO users (id, email, password_hash, full_name, role, is_active, created_at) VALUES
  (X'019501a0000070008000000000000001', 'admin@korsholm.studio', '$argon2id$v=19$m=19456,t=2,p=1$5SzigynGxF082QauYLEKkQ$mUg8iNf+qtxtR0XK1KYXK2xIRFgMIRbHNVUEQFfdff0', 'Freja Korsholm', 'ROLE_ADMIN', 1, '2026-01-10T09:00:00Z'),
  (X'019501a0000070008000000000000002', 'claire.lindqvist@example.com', '$argon2id$v=19$m=19456,t=2,p=1$1Dq8gKPjMdZxEI2iJcxblQ$6WqQ/S8lvgnXTpmiDVajQiz+66yaa1eCINDw+TvIrOs', 'Claire Lindqvist', 'ROLE_CUSTOMER', 1, '2026-02-14T11:30:00Z');

-- 2. Clothing Categories
INSERT OR IGNORE INTO categories (id, name, slug, description, sort_order, parent_id) VALUES
  (X'019501a0000070008000000000000101', 'Outerwear', 'outerwear', 'Architectural boiled wool coats, technical macs, and weatherproof tailoring.', 1, NULL),
  (X'019501a0000070008000000000000102', 'Knitwear', 'knitwear', 'Heavyweight Scottish merino, brushed alpaca, and rib-knit winter layers.', 2, NULL),
  (X'019501a0000070008000000000000103', 'Shirting', 'shirting', 'Crisp Portuguese poplin, brushed organic twill, and studio overshirts.', 3, NULL),
  (X'019501a0000070008000000000000104', 'Trousers', 'trousers', 'Double-pleated virgin wool tailoring and Japanese selvedge work trousers.', 4, NULL),
  (X'019501a0000070008000000000000105', 'Accessories', 'accessories', 'Woven cashmere scarves, ribbed beanies, and vegetable-tanned leather goods.', 5, NULL);

-- 3. Seasonal Collections
INSERT OR IGNORE INTO collections (id, name, slug, season, description, is_active, launched_at) VALUES
  (X'019501a0000070008000000000000201', 'Autumn / Winter 2026', 'aw26-nordic-wool', 'AW26', 'Monochrome coastal outerwear and sculptural winter knitwear crafted in Copenhagen.', 1, '2026-09-01T08:00:00Z'),
  (X'019501a0000070008000000000000202', 'Copenhagen Essentials', 'copenhagen-essentials', 'CORE', 'Year-round foundational silhouettes in organic cotton, poplin, and worsted wool.', 1, '2026-01-15T08:00:00Z'),
  (X'019501a0000070008000000000000203', 'Nordic Linen Capsule', 'nordic-linen-capsule', 'SS26', 'Lightweight Belgian linen tailoring for northern summer evenings.', 1, '2026-05-01T08:00:00Z');

-- 4. Ready-to-Wear Products
INSERT OR IGNORE INTO products (id, name, slug, description, composition, care_instructions, base_price, currency, fit, gender, is_featured, is_active, category_id, collection_id, created_at) VALUES
  (X'019501a0000070008000000000000301', 'Skagen Boiled Wool Overcoat', 'skagen-boiled-wool-overcoat', 'Double-breasted relaxed overcoat tailored from 520gsm Italian boiled wool with genuine horn buttons and cupro sleeve lining.', '80% Virgin Wool, 20% Recycled Polyamide', 'Dry clean only. Steam lightly inside out.', 420.00, 'EUR', 'relaxed', 'unisex', 1, 1, X'019501a0000070008000000000000101', X'019501a0000070008000000000000201', '2026-09-02T10:00:00Z'),
  (X'019501a0000070008000000000000302', 'Aarhus Waxed Storm Parka', 'aarhus-waxed-storm-parka', 'Seam-taped weatherproof parka cut from Scottish Halley Stevensons waxed cotton with detachable quilted wool liner.', '100% Waxed Organic Cotton; Lining: 100% Wool', 'Sponge clean cold. Re-wax annually.', 380.00, 'EUR', 'oversized', 'unisex', 1, 1, X'019501a0000070008000000000000101', X'019501a0000070008000000000000201', '2026-09-05T10:00:00Z'),
  (X'019501a0000070008000000000000303', 'Vesterbro Heavy Merino Crewneck', 'vesterbro-heavy-merino-crewneck', 'Five-gauge fisherman-rib crewneck knitted seamlessly in Scotland from extra-fine non-mulesed merino wool.', '100% Extra-Fine Merino Wool', 'Hand wash cold flat dry.', 210.00, 'EUR', 'regular', 'unisex', 1, 1, X'019501a0000070008000000000000102', X'019501a0000070008000000000000201', '2026-09-10T10:00:00Z'),
  (X'019501a0000070008000000000000304', 'Bornholm Brushed Alpaca Cardigan', 'bornholm-brushed-alpaca-cardigan', 'Softly brushed Peruvian baby alpaca cardigan with dropped shoulders and smoked corozo buttons.', '78% Baby Alpaca, 22% Recycled Nylon', 'Hand wash cold with wool detergent.', 245.00, 'EUR', 'relaxed', 'women', 0, 1, X'019501a0000070008000000000000102', X'019501a0000070008000000000000201', '2026-09-14T10:00:00Z'),
  (X'019501a0000070008000000000000305', 'Nyhavn Crisp Poplin Shirt', 'nyhavn-crisp-poplin-shirt', 'Architectural studio shirt cut from two-ply 120/2 Portuguese organic cotton poplin with concealed placket.', '100% Organic Cotton Poplin', 'Machine wash 30C gentle. Warm iron.', 145.00, 'EUR', 'tailored', 'unisex', 1, 1, X'019501a0000070008000000000000103', X'019501a0000070008000000000000202', '2026-02-01T10:00:00Z'),
  (X'019501a0000070008000000000000306', 'Nordhavn Linen Camp Shirt', 'nordhavn-linen-camp-shirt', 'Relaxed camp-collar overshirt woven from washed 185gsm Belgian flax linen.', '100% Belgian Flax Linen', 'Machine wash 30C. Line dry.', 160.00, 'EUR', 'relaxed', 'men', 0, 1, X'019501a0000070008000000000000103', X'019501a0000070008000000000000203', '2026-05-03T10:00:00Z'),
  (X'019501a0000070008000000000000307', 'Frederiksberg Pleated Wool Trouser', 'frederiksberg-pleated-wool-trouser', 'Full-length double-pleated wide-leg trouser tailored from breathable Italian tropical virgin wool.', '100% Virgin Wool', 'Dry clean recommended.', 230.00, 'EUR', 'relaxed', 'unisex', 1, 1, X'019501a0000070008000000000000104', X'019501a0000070008000000000000202', '2026-02-10T10:00:00Z'),
  (X'019501a0000070008000000000000308', 'Oresund Cashmere Rib Scarf', 'oresund-cashmere-rib-scarf', 'Generously proportioned 210cm scarf knitted from recycled Grade-A Mongolian cashmere.', '100% Recycled Cashmere', 'Hand wash cold. Dry flat.', 135.00, 'EUR', 'regular', 'unisex', 0, 1, X'019501a0000070008000000000000105', X'019501a0000070008000000000000201', '2026-09-20T10:00:00Z');

-- 5. Size & Color SKU Variants (20 active SKUs with live stock)
INSERT OR IGNORE INTO product_variants (id, product_id, sku, size, color, color_hex, price, compare_at_price, stock_quantity, is_active) VALUES
  (X'019501a0000070008000000000000401', X'019501a0000070008000000000000301', 'KH-COAT-OBS-S', 's', 'Obsidian', '#1A1B1E', 420.00, 490.00, 8, 1),
  (X'019501a0000070008000000000000402', X'019501a0000070008000000000000301', 'KH-COAT-OBS-M', 'm', 'Obsidian', '#1A1B1E', 420.00, 490.00, 14, 1),
  (X'019501a0000070008000000000000403', X'019501a0000070008000000000000301', 'KH-COAT-OBS-L', 'l', 'Obsidian', '#1A1B1E', 420.00, 490.00, 6, 1),
  (X'019501a0000070008000000000000404', X'019501a0000070008000000000000301', 'KH-COAT-OAT-M', 'm', 'Oatmeal', '#D8CFC2', 420.00, NULL, 10, 1),
  (X'019501a0000070008000000000000405', X'019501a0000070008000000000000302', 'KH-PARK-FOR-M', 'm', 'Deep Forest', '#24362D', 380.00, NULL, 12, 1),
  (X'019501a0000070008000000000000406', X'019501a0000070008000000000000302', 'KH-PARK-FOR-L', 'l', 'Deep Forest', '#24362D', 380.00, NULL, 9, 1),
  (X'019501a0000070008000000000000407', X'019501a0000070008000000000000303', 'KH-KNIT-CHK-S', 's', 'Chalk', '#F2EFE9', 210.00, NULL, 15, 1),
  (X'019501a0000070008000000000000408', X'019501a0000070008000000000000303', 'KH-KNIT-CHK-M', 'm', 'Chalk', '#F2EFE9', 210.00, NULL, 20, 1),
  (X'019501a0000070008000000000000409', X'019501a0000070008000000000000303', 'KH-KNIT-SLT-L', 'l', 'Nordic Slate', '#4B5563', 210.00, NULL, 11, 1),
  (X'019501a0000070008000000000000410', X'019501a0000070008000000000000304', 'KH-CARD-SND-XS', 'xs', 'Sandstone', '#C7B8A1', 245.00, NULL, 7, 1),
  (X'019501a0000070008000000000000411', X'019501a0000070008000000000000304', 'KH-CARD-SND-S', 's', 'Sandstone', '#C7B8A1', 245.00, NULL, 9, 1),
  (X'019501a0000070008000000000000412', X'019501a0000070008000000000000305', 'KH-SHRT-WHT-S', 's', 'Optical White', '#FAFAFA', 145.00, NULL, 25, 1),
  (X'019501a0000070008000000000000413', X'019501a0000070008000000000000305', 'KH-SHRT-WHT-M', 'm', 'Optical White', '#FAFAFA', 145.00, NULL, 30, 1),
  (X'019501a0000070008000000000000414', X'019501a0000070008000000000000305', 'KH-SHRT-ICE-L', 'l', 'Ice Blue', '#CBD5E1', 145.00, NULL, 18, 1),
  (X'019501a0000070008000000000000415', X'019501a0000070008000000000000306', 'KH-LINN-FLX-M', 'm', 'Raw Flax', '#D6CBB8', 160.00, NULL, 16, 1),
  (X'019501a0000070008000000000000416', X'019501a0000070008000000000000306', 'KH-LINN-FLX-L', 'l', 'Raw Flax', '#D6CBB8', 160.00, NULL, 12, 1),
  (X'019501a0000070008000000000000417', X'019501a0000070008000000000000307', 'KH-TRSR-CHR-S', 's', 'Charcoal', '#2E3035', 230.00, NULL, 14, 1),
  (X'019501a0000070008000000000000418', X'019501a0000070008000000000000307', 'KH-TRSR-CHR-M', 'm', 'Charcoal', '#2E3035', 230.00, NULL, 19, 1),
  (X'019501a0000070008000000000000419', X'019501a0000070008000000000000308', 'KH-SCRF-OBS-OS', 'one_size', 'Obsidian', '#1A1B1E', 135.00, NULL, 24, 1),
  (X'019501a0000070008000000000000420', X'019501a0000070008000000000000308', 'KH-SCRF-OAT-OS', 'one_size', 'Oatmeal', '#D8CFC2', 135.00, NULL, 22, 1);

-- 6. Saved Customer Addresses
INSERT OR IGNORE INTO addresses (id, user_id, label, recipient_name, line1, line2, city, postal_code, country_code, phone, is_default) VALUES
  (X'019501a0000070008000000000000501', X'019501a0000070008000000000000002', 'Home', 'Claire Lindqvist', 'Bredgade 42, 3. th', NULL, 'Copenhagen', '1260', 'DK', '+45 31 12 45 67', 1),
  (X'019501a0000070008000000000000502', X'019501a0000070008000000000000002', 'Studio', 'Claire Lindqvist', 'Refshalevej 163A', 'Unit 4', 'Copenhagen', '1432', 'DK', '+45 31 12 45 67', 0);

-- 7. Promotional Codes
INSERT OR IGNORE INTO promo_codes (id, code, description, discount_type, discount_value, min_order_amount, max_uses, used_count, is_active, expires_at) VALUES
  (X'019501a0000070008000000000000601', 'WELCOME15', '15% off orders over 100 EUR', 'percentage', 15.00, 100.00, 1000, 0, 1, '2027-12-31T23:59:59Z'),
  (X'019501a0000070008000000000000602', 'WINTER50', '50 EUR off winter outerwear and knitwear orders over 300 EUR', 'fixed', 50.00, 300.00, 250, 0, 1, '2027-03-31T23:59:59Z'),
  (X'019501a0000070008000000000000603', 'ARCHIVE10', 'Expired archive preview discount', 'percentage', 10.00, 50.00, 50, 50, 0, '2025-12-31T23:59:59Z');

-- 8. Sample Garment Reviews
INSERT OR IGNORE INTO reviews (id, product_id, user_id, author_name, rating, fit_feedback, title, comment, verified_purchase, created_at) VALUES
  (X'019501a0000070008000000000000701', X'019501a0000070008000000000000301', X'019501a0000070008000000000000002', 'Claire Lindqvist', 5, 'true_to_size', 'Structured drape with zero bulk', 'The 520gsm boiled wool handles Copenhagen wind effortlessly while staying crisp at the shoulder.', 1, '2026-10-05T14:20:00Z'),
  (X'019501a0000070008000000000000702', X'019501a0000070008000000000000303', X'019501a0000070008000000000000002', 'Claire Lindqvist', 5, 'true_to_size', 'Warmest knit in my wardrobe', 'Dense five-gauge merino without any itch. Chalk color pairs cleanly with dark tailoring.', 1, '2026-10-12T16:45:00Z'),
  (X'019501a0000070008000000000000703', X'019501a0000070008000000000000305', X'019501a0000070008000000000000001', 'Freja Korsholm', 5, 'runs_small', 'Crisp collar, size up for relaxed fit', 'Tailored cleanly through the chest; take one size up if you prefer an oversized studio silhouette.', 0, '2026-06-18T11:00:00Z');
