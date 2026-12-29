-- 事件日志增加英文文案（旧事件为空串，前端回退到中文 message）
ALTER TABLE events ADD COLUMN message_en TEXT NOT NULL DEFAULT '';
