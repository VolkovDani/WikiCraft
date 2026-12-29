-- the colours chosen for the values of select and multi-select properties in a space; a value
-- without one gets a colour from its text. `key` and `value` are in lower case.
CREATE TABLE property_colors (
    space_id uuid NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    key      text NOT NULL,
    value    text NOT NULL,
    color    text NOT NULL CHECK (color IN ('gray', 'brown', 'orange', 'yellow', 'green', 'blue', 'purple', 'pink', 'red')),
    PRIMARY KEY (space_id, key, value)
);
