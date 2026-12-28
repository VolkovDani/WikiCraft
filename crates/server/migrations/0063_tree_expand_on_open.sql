-- whether a click on a title in the page tree also expands its child pages
ALTER TABLE users ADD COLUMN tree_expand_on_open boolean NOT NULL DEFAULT true;
