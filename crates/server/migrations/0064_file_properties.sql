-- page properties with files: `value` is the list of the ids of attachments of the page,
-- `text_value` their names joined by ", "
ALTER TABLE page_properties DROP CONSTRAINT page_properties_kind_check;
ALTER TABLE page_properties ADD CONSTRAINT page_properties_kind_check
    CHECK (kind IN ('text', 'number', 'date', 'user', 'select', 'multiselect', 'url', 'page', 'file'));
