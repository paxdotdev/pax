use pax_kit::*;

#[pax]
pub struct Movie {
    pub id: usize,
    pub slug: String,
    pub title: String,
    pub year: String,
    pub runtime: String,
    pub rating: String,
    pub genres: String,
    pub synopsis: String,
    pub still: String,
    pub thumbnail: String,
}

#[pax]
pub struct Shelf {
    pub id: usize,
    pub title: String,
    pub movies: Vec<Movie>,
}

pub fn catalog() -> Vec<Movie> {
    serde_json::from_str(include_str!("../catalog.json")).expect("checked-in film catalog is valid")
}

pub fn shelves(movies: &[Movie]) -> Vec<Shelf> {
    let mut shelves: Vec<Shelf> = [
        "Your next great watch",
        "New to Paxflix",
        "Stories that stay with you",
        "Escape the everyday",
        "A different point of view",
        "The weekend edit",
        "Go somewhere new",
        "After hours",
        "Unexpected connections",
        "Worth another look",
    ]
    .iter()
    .enumerate()
    .map(|(id, title)| Shelf {
        id,
        title: (*title).into(),
        // All placements are real nodes; films repeat evenly without reshuffling.
        movies: (0..10)
            .map(|col| movies[(id * 10 + col) % movies.len()].clone())
            .collect(),
    })
    .collect();

    // Keep the original browsing order, then add collections with deliberate
    // selections rather than repeating another rotation of the same ten cards.
    for (title, film_ids) in [
        ("Worlds beyond ours", [0, 3, 8, 18, 20, 23, 27, 30, 32, 11]),
        (
            "Love and other detours",
            [6, 13, 21, 29, 33, 4, 2, 9, 16, 26],
        ),
        ("Keep you guessing", [1, 7, 11, 14, 18, 27, 28, 30, 33, 0]),
        ("The great wide open", [5, 15, 17, 19, 24, 26, 34, 3, 9, 32]),
        ("One more chance", [12, 22, 25, 4, 16, 5, 15, 10, 21, 31]),
        ("Together, somehow", [2, 6, 9, 10, 13, 21, 26, 29, 31, 32]),
        ("Turn up the volume", [16, 4, 25, 10, 21, 29, 12, 22, 6, 32]),
        ("Far from familiar", [8, 30, 3, 0, 20, 18, 23, 27, 5, 26]),
        (
            "Small moments, big stories",
            [31, 13, 2, 24, 34, 9, 17, 11, 6, 22],
        ),
        ("Under cover of night", [1, 7, 14, 28, 18, 33, 11, 0, 4, 30]),
        (
            "Take the scenic route",
            [21, 17, 19, 26, 15, 9, 5, 33, 24, 2],
        ),
        ("Signals from afar", [0, 30, 8, 18, 20, 3, 26, 27, 11, 5]),
        (
            "An unexpected holiday",
            [21, 2, 10, 29, 6, 9, 15, 32, 13, 31],
        ),
        ("Beneath the surface", [3, 7, 26, 1, 15, 11, 24, 14, 17, 34]),
        ("Life on stage", [4, 16, 25, 32, 28, 22, 23, 12, 6, 10]),
        ("At the edge of town", [19, 14, 5, 11, 18, 12, 24, 31, 9, 7]),
        ("Chance encounters", [6, 21, 33, 1, 29, 13, 10, 17, 4, 9]),
        ("Against the clock", [12, 30, 28, 22, 18, 0, 1, 7, 27, 8]),
        ("Wild places", [34, 24, 5, 3, 2, 26, 15, 17, 19, 31]),
        (
            "Under distant skies",
            [8, 0, 20, 30, 23, 32, 25, 19, 17, 26],
        ),
        (
            "Kitchen table stories",
            [10, 31, 2, 29, 6, 13, 21, 9, 22, 16],
        ),
        ("The night shift", [1, 18, 28, 14, 30, 4, 7, 33, 0, 8]),
        ("Chasing a dream", [22, 12, 16, 4, 25, 32, 6, 15, 8, 9]),
        (
            "Off the beaten path",
            [17, 26, 5, 19, 15, 24, 3, 10, 21, 34],
        ),
        (
            "Through the looking glass",
            [27, 23, 32, 11, 20, 6, 13, 0, 3, 18],
        ),
        ("Departure lounge", [33, 9, 21, 1, 8, 26, 30, 17, 5, 29]),
        ("Changing seasons", [24, 2, 29, 16, 31, 15, 34, 17, 11, 13]),
        ("Front row seats", [25, 4, 22, 12, 16, 32, 28, 10, 23, 21]),
        ("Vanishing points", [18, 8, 19, 20, 0, 7, 27, 26, 5, 14]),
        ("City after dark", [28, 18, 4, 1, 33, 16, 10, 6, 7, 29]),
        (
            "Tales for a rainy day",
            [23, 31, 27, 2, 34, 13, 15, 6, 11, 32],
        ),
        ("Closing credits", [9, 20, 33, 25, 2, 13, 24, 22, 15, 0]),
    ] {
        shelves.push(Shelf {
            id: shelves.len(),
            title: title.into(),
            movies: film_ids
                .iter()
                .map(|id| {
                    movies
                        .iter()
                        .find(|movie| movie.id == *id)
                        .expect("curated film belongs to the catalog")
                        .clone()
                })
                .collect(),
        });
    }
    shelves
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn catalog_assets_and_identities_are_complete() {
        let movies = catalog();
        assert_eq!(movies.len(), 35);
        assert_eq!(
            movies.iter().map(|m| &m.slug).collect::<HashSet<_>>().len(),
            35
        );
        for (id, movie) in movies.iter().enumerate() {
            assert_eq!(movie.id, id);
            assert!(!movie.title.is_empty() && !movie.synopsis.is_empty());
            for asset in [&movie.still, &movie.thumbnail] {
                assert!(
                    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join(asset)
                        .is_file(),
                    "{asset}"
                );
            }
        }
    }

    #[test]
    fn shelves_preserve_identity_and_include_every_film() {
        let movies = catalog();
        let rows = shelves(&movies);
        let mut counts = vec![0; movies.len()];
        assert_eq!(rows.len(), 42);
        assert_eq!(
            rows.iter()
                .map(|row| &row.title)
                .collect::<HashSet<_>>()
                .len(),
            42
        );
        for (id, row) in rows.iter().enumerate() {
            assert_eq!(row.id, id);
            assert_eq!(row.movies.len(), 10);
            assert_eq!(
                row.movies
                    .iter()
                    .map(|m| m.id)
                    .collect::<HashSet<_>>()
                    .len(),
                10
            );
            for movie in &row.movies {
                counts[movie.id] += 1;
                let original = &movies[movie.id];
                assert_eq!(movie.title, original.title);
                assert_eq!(movie.still, original.still);
                assert_eq!(movie.thumbnail, original.thumbnail);
                assert_eq!(movie.synopsis, original.synopsis);
            }
        }
        assert_eq!(counts.iter().sum::<usize>(), 420);
        assert!(counts.iter().all(|count| *count >= 2));
        for (index, row) in rows.iter().enumerate().skip(10) {
            let selection: HashSet<_> = row.movies.iter().map(|movie| movie.id).collect();
            assert!(
                rows[..index].iter().all(|other| {
                    other
                        .movies
                        .iter()
                        .map(|movie| movie.id)
                        .collect::<HashSet<_>>()
                        != selection
                }),
                "new collection repeats an existing selection: {}",
                row.title
            );
        }
    }
}
