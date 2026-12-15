-- The archives split in parts, each part a link of the same host, as the lists give them apart
-- from their links (`uriGroups`): a JSON array of arrays, the parts of each in order. `NULL` when
-- the download has none. Lists read before this have none until they are read again.
ALTER TABLE source_downloads ADD COLUMN uri_groups TEXT;
