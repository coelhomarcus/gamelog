-- What the user wrote about an image of the gallery: where it was taken, what it shows.
ALTER TABLE gallery_images ADD COLUMN note TEXT NOT NULL DEFAULT '';
