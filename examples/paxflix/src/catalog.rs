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
    shelves_with_limit(movies, 0)
}

pub(super) fn shelves_with_limit(movies: &[Movie], limit: usize) -> Vec<Shelf> {
    let limit = if limit == 0 { usize::MAX } else { limit };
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
    .take(limit)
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
        ("One more encore", [4, 25, 16, 22, 12, 32, 10, 15, 23, 31]),
        ("Saltwater stories", [26, 15, 3, 1, 7, 17, 24, 5, 34, 21]),
        ("Before sunrise", [28, 0, 33, 4, 1, 14, 23, 20, 18, 30]),
        (
            "Letters and postcards",
            [29, 9, 17, 13, 26, 21, 33, 6, 18, 28],
        ),
        ("Into the woods", [14, 34, 7, 24, 11, 5, 31, 23, 2, 17]),
        ("The comeback trail", [12, 22, 25, 16, 4, 9, 26, 15, 19, 2]),
        (
            "A little bit of magic",
            [23, 27, 32, 18, 11, 20, 6, 29, 34, 8],
        ),
        (
            "Strangers in transit",
            [33, 13, 1, 21, 19, 9, 17, 28, 30, 5],
        ),
        ("Race to the finish", [22, 12, 28, 10, 0, 18, 1, 32, 30, 19]),
        ("Family secrets", [24, 27, 26, 2, 31, 12, 15, 11, 9, 14]),
        ("On another planet", [20, 30, 8, 32, 3, 0, 23, 18, 34, 27]),
        ("Summer in the air", [16, 2, 21, 15, 26, 31, 22, 9, 6, 10]),
        ("The last crossing", [1, 19, 15, 26, 5, 33, 3, 9, 7, 12]),
        ("Love by design", [6, 29, 13, 4, 33, 21, 10, 11, 16, 25]),
        ("Off the map", [30, 5, 3, 19, 26, 32, 7, 8, 34, 17]),
        ("Made by hand", [15, 6, 11, 27, 10, 32, 9, 16, 29, 31]),
        ("Unfinished business", [25, 12, 4, 26, 24, 9, 27, 1, 11, 31]),
        ("Follow the clues", [7, 33, 14, 0, 18, 1, 27, 24, 30, 28]),
        (
            "A place at the table",
            [10, 31, 9, 2, 21, 6, 29, 22, 15, 16],
        ),
        ("On borrowed time", [18, 27, 0, 28, 13, 4, 30, 1, 8, 10]),
        ("Little heroes", [32, 23, 34, 15, 22, 16, 27, 2, 8, 31]),
        ("Down the coast", [21, 1, 26, 17, 3, 7, 15, 9, 33, 24]),
        ("Just the two of us", [13, 6, 4, 33, 29, 21, 5, 19, 15, 2]),
        (
            "Hidden in plain sight",
            [11, 18, 34, 7, 3, 14, 27, 29, 20, 24],
        ),
        ("Open roads", [9, 12, 19, 25, 17, 5, 2, 28, 21, 22]),
        (
            "Written in the stars",
            [0, 23, 30, 8, 20, 13, 6, 33, 32, 27],
        ),
        (
            "Small town legends",
            [22, 16, 31, 25, 2, 29, 24, 12, 14, 15],
        ),
        (
            "The sound of suspense",
            [14, 0, 1, 18, 28, 7, 30, 11, 4, 27],
        ),
        (
            "High above the clouds",
            [8, 32, 5, 30, 23, 20, 17, 0, 12, 19],
        ),
        ("Sibling stories", [2, 26, 12, 31, 24, 9, 15, 27, 10, 22]),
        ("Life finds a way", [34, 20, 24, 8, 17, 7, 3, 11, 31, 5]),
        ("A change of plans", [21, 33, 6, 10, 29, 9, 13, 19, 25, 32]),
        ("Brave new frontiers", [19, 3, 30, 20, 5, 26, 15, 8, 0, 32]),
        ("Behind the curtain", [25, 4, 11, 32, 16, 10, 6, 22, 27, 23]),
        ("Winter escapes", [29, 5, 24, 14, 31, 2, 21, 13, 6, 33]),
        ("Out for delivery", [28, 9, 18, 23, 0, 33, 26, 29, 1, 32]),
        ("Weather the storm", [17, 7, 15, 5, 26, 3, 24, 8, 19, 34]),
        ("Rivals and allies", [10, 29, 22, 19, 12, 4, 16, 5, 26, 6]),
        (
            "Once upon a midnight",
            [27, 14, 23, 33, 4, 0, 18, 1, 28, 11],
        ),
        ("Back to our roots", [31, 24, 2, 9, 25, 22, 12, 26, 34, 16]),
        ("Last stop together", [33, 1, 13, 19, 21, 9, 15, 26, 5, 30]),
        ("Until next time", [15, 13, 4, 23, 2, 25, 31, 6, 9, 0]),
    ] {
        if shelves.len() == limit {
            break;
        }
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
    fn shelf_limit_preserves_the_catalog_prefix() {
        let movies = catalog();
        let full = shelves(&movies);
        for (limit, count) in [(1, 1), (10, 10), (21, 21), (0, 84), (usize::MAX, 84)] {
            let rows = shelves_with_limit(&movies, limit);
            assert_eq!(rows.len(), count);
            for (row, original) in rows.iter().zip(&full) {
                assert_eq!(row.id, original.id);
                assert_eq!(row.title, original.title);
                assert!(row
                    .movies
                    .iter()
                    .map(|movie| movie.id)
                    .eq(original.movies.iter().map(|movie| movie.id)));
            }
        }
    }

    #[test]
    fn four_preview_shelves_include_every_movie() {
        let movies = catalog();
        let rows = shelves_with_limit(&movies, 4);
        let visible_ids: HashSet<_> = rows
            .iter()
            .flat_map(|row| row.movies.iter().map(|movie| movie.id))
            .collect();
        assert_eq!(rows.len(), 4);
        assert!(movies.iter().all(|movie| visible_ids.contains(&movie.id)));
    }

    #[test]
    fn shelves_preserve_identity_and_include_every_film() {
        let movies = catalog();
        let rows = shelves(&movies);
        let mut counts = vec![0; movies.len()];
        assert_eq!(rows.len(), 84);
        assert_eq!(
            rows.iter()
                .map(|row| &row.title)
                .collect::<HashSet<_>>()
                .len(),
            rows.len()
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
        assert_eq!(counts.iter().sum::<usize>(), 840);
        assert!(counts.iter().all(|count| *count >= 2));
        // The desktop benchmark scores the four posters at the start of each rail.
        let posters = |s: &Shelf| std::array::from_fn::<_, 4, _>(|i| s.movies[i].id);
        for (index, row) in rows.iter().enumerate().skip(10) {
            assert!(
                rows[..index]
                    .iter()
                    .all(|other| posters(other) != posters(row)),
                "new collection repeats the same opening posters: {}",
                row.title
            );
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
