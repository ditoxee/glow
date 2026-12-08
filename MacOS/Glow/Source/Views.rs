use crate::{
    contracts::{ESource, SArtistSearchResult, STrack, time_label},
    home, player_view,
    state::{CGlow, EPage, ESearchArtists},
    style::*,
    yandex::SYandexPlaylist,
};
use rune::{Align, El, GrowthSpec, Side, TextStyle, Tx, col, el, row, text_input};
use std::collections::HashSet;

const TRACK_HEIGHT: f32 = 49.0;
// Ограничивает список треков каждого сервиса в общей выдаче.
const SEARCH_TRACK_PREVIEW: usize = 5;
// Порядок источников соответствует индексам результатов поиска.
const SEARCH_SOURCES: [ESource; 2] = [ESource::Yandex, ESource::YouTube];

pub fn page(state: &CGlow) -> El {
    match &state.c_Page {
        EPage::Home => home::home(state),
        EPage::Search => search(state),
        EPage::SearchTracks(source) => search_tracks(state, *source, usize::MAX),
        EPage::Library => library(state),
        EPage::Playlists => playlists(state),
        EPage::Favorites => favorites(state),
        EPage::Recents => songs(state, "Недавно слушали", state.c_Recent.clone()),
        EPage::Downloads => songs(state, "Загрузки", state.c_Library.downloads.clone()),
        EPage::Albums => browse_entities(state, false),
        EPage::Artists => browse_entities(state, true),
        EPage::Settings => settings(state),
        EPage::YandexPlaylist(kind) => yandex_playlist(state, *kind),
        EPage::Playlist(name) => songs(
            state,
            name,
            state.c_Lists.get(name).cloned().unwrap_or_default(),
        ),
        EPage::Album => album(state),
        EPage::Artist => artist(state),
        EPage::Track => player_view::expanded(state),
    }
}

fn stack(title: &str) -> El {
    col()
        .w_full()
        .gap(14.0)
        .child(label(title, 29.0, 650.0, PRIMARY))
}

fn search(state: &CGlow) -> El {
    let mut content = stack("Поиск");
    let has_artist_search = state
        .c_ArtistSearch
        .iter()
        .any(|result| !matches!(result, ESearchArtists::Idle));
    if !has_artist_search
        && state.c_Search.text.trim().is_empty()
        && state.c_Results.iter().all(Vec::is_empty)
    {
        return content.child(label("Найди трек или исполнителя", 13.0, 480.0, MUTED));
    }
    if has_artist_search {
        content = content.child(search_artists(state));
    }
    content
        .children(SEARCH_SOURCES.map(|source| search_tracks(state, source, SEARCH_TRACK_PREVIEW)))
}

fn search_tracks(state: &CGlow, source: ESource, limit: usize) -> El {
    let index = usize::from(source == ESource::YouTube);
    let tracks = &state.c_Results[index];
    let mut group = col().w_full().gap(3.0).child(
        row()
            .gap(6.0)
            .items_center()
            .child(source_icon(source, 24.0))
            .child(label(source.label(), 17.0, 620.0, PRIMARY)),
    );
    if tracks.is_empty() {
        let message = if state.c_SearchPending[index] {
            "Ищем…"
        } else {
            state.c_SearchErrors[index]
                .as_deref()
                .unwrap_or("Треки не найдены")
        };
        return group.child(label(message, 13.0, 470.0, MUTED));
    }
    group = group.children(
        tracks
            .iter()
            .take(limit)
            .map(|track| track_row(state, track, false)),
    );
    if tracks.len() > limit {
        group = group.child(row().child(search_more(source)));
    }
    group
}

fn search_more(source: ESource) -> El {
    let key = format!("search-more-{source:?}");
    pill(&key, "Показать ещё", EIcon::Forward)
        .label(format!("Показать ещё треки — {}", source.label()))
        .on_press_tx(move |state: &mut CGlow, tx| {
            state.go(EPage::SearchTracks(source));
            tx.scroll_to("main-scroll", 0.0, 0.0);
        })
}

fn search_artists(state: &CGlow) -> El {
    let mut group = col()
        .w_full()
        .gap(6.0)
        .child(label("Исполнители", 17.0, 620.0, PRIMARY));
    if let Some(cards) = search_artist_cards(state) {
        group = group.child(cards);
    } else if state
        .c_ArtistSearch
        .iter()
        .any(|result| matches!(result, ESearchArtists::Pending))
    {
        group = group.child(label("Ищем…", 13.0, 470.0, MUTED));
    } else if state
        .c_ArtistSearch
        .iter()
        .all(|result| matches!(result, ESearchArtists::Found(_)))
    {
        group = group.child(label("Исполнители не найдены", 13.0, 470.0, MUTED));
    }
    for (result, source) in state.c_ArtistSearch.iter().zip(SEARCH_SOURCES) {
        if let ESearchArtists::Failed(error) = result {
            group = group.child(
                label(
                    format!("Поиск исполнителей недоступен — {}", source.label()),
                    13.0,
                    470.0,
                    MUTED,
                )
                .help(error),
            );
        }
    }
    group
}

fn search_artist_cards(state: &CGlow) -> Option<El> {
    let artists = state.c_ArtistSearch.each_ref().map(ESearchArtists::artists);
    let count = artists[0].len().max(artists[1].len());
    if count == 0 {
        return None;
    }
    let cards = (0..count).flat_map(|rank| {
        artists
            .into_iter()
            .zip(SEARCH_SOURCES)
            .filter_map(move |(matches, source)| {
                matches
                    .get(rank)
                    .map(|artist| search_artist_card(state, source, artist))
            })
    });
    Some(
        col()
            .key("search-artists")
            .w_full()
            .min_w(0.0)
            .scroll_x()
            .child(row().gap(8.0).children(cards)),
    )
}

fn search_artist_card(state: &CGlow, source: ESource, artist: &SArtistSearchResult) -> El {
    // Фиксированная ширина сохраняет размер карточек внутри прокручиваемой ленты.
    const CARD_WIDTH: f32 = 121.0;
    // Портрет помещается в карточку вместе с именем и значком сервиса.
    const ARTWORK_SIZE: f32 = 70.0;
    let reference = artist.s_Reference.clone();
    let cover = artist.s_Cover.clone();
    let key = format!("search-artist-{source:?}-{}", reference.s_Id);
    let title = format!("{} — {}", reference.s_Name, source.label());
    action(&key, &title)
        .w(CARD_WIDTH)
        .min_w(CARD_WIDTH)
        .px(8.0)
        .py(8.0)
        .gap(6.0)
        .fill(color(CONTROL))
        .child(artwork(state, cover, ARTWORK_SIZE, ARTWORK_SIZE / 2.0))
        .child(label(reference.s_Name.clone(), 12.5, 550.0, PRIMARY).truncate())
        .child(source_icon(source, 16.0))
        .on_press_tx(move |state: &mut CGlow, tx| {
            state.open_search_artist(source, reference.clone());
            tx.scroll_to("main-scroll", 0.0, 0.0);
        })
}

fn library(state: &CGlow) -> El {
    stack("Моя музыка")
        .child(
            row()
                .gap(8.0)
                .child(
                    pill("import", "Добавить файлы", EIcon::Plus).on_press_tx(CGlow::import_files),
                )
                .child(
                    pill("downloads", "Загрузки", EIcon::Download)
                        .on_press(|state: &mut CGlow| state.go(EPage::Downloads)),
                ),
        )
        .children(
            state
                .music()
                .iter()
                .take(150)
                .map(|track| track_row(state, track, false)),
        )
}

fn songs(state: &CGlow, title: &str, tracks: Vec<STrack>) -> El {
    let list = tracks.clone();
    let mut page = stack(title);
    if list.is_empty() {
        return page.child(label("Здесь пока нет треков", 13.0, 480.0, MUTED));
    }
    page = page.child(
        pill("play-list", "Слушать", EIcon::Play)
            .on_press(move |state: &mut CGlow| state.play_queue(list.clone(), 0)),
    );
    page.children(tracks.iter().map(|track| track_row(state, track, false)))
}

fn favorites(state: &CGlow) -> El {
    let filters = row().gap(7.0).children(
        [
            (None, "Все", "favorites-all", EIcon::Heart),
            (
                Some(ESource::Yandex),
                "Яндекс Музыка",
                "favorites-yandex",
                EIcon::Yandex,
            ),
            (
                Some(ESource::YouTube),
                "YouTube Music",
                "favorites-youtube",
                EIcon::YouTube,
            ),
            (
                Some(ESource::Local),
                "Локальные",
                "favorites-local",
                EIcon::File,
            ),
        ]
        .map(|(source, title, key, symbol)| {
            pill(key, title, symbol)
                .fill(color(if source == state.c_FavoriteSource {
                    SELECTED
                } else {
                    CONTROL
                }))
                .on_press_tx(move |state: &mut CGlow, tx| {
                    state.favorite_source(source);
                    tx.scroll_to("main-scroll", 0.0, 0.0);
                })
        }),
    );
    let page = stack("Любимые")
        .child(filters)
        .child(favorites_status(state));
    if state.c_FavoriteRows.is_empty() {
        return page.child(label("Здесь пока нет любимых треков", 13.0, 480.0, MUTED));
    }
    page.child(
        pill("play-favorites", "Слушать", EIcon::Play).on_press(|state: &mut CGlow| {
            state.play_queue(state.c_FavoriteRows.to_vec(), 0);
        }),
    )
    .child(favorite_rows(state))
}

fn favorites_status(state: &CGlow) -> El {
    if state.c_AreLikesPending {
        return label("Обновляем любимые треки Яндекса…", 12.0, 470.0, MUTED);
    }
    if let Some(error) = &state.c_LikesError {
        return row()
            .items_center()
            .gap(8.0)
            .child(label(format!("Яндекс Музыка · {error}"), 12.0, 470.0, MUTED).wrap())
            .child(
                pill("refresh-likes", "Повторить", EIcon::Repeat).on_press(CGlow::refresh_likes),
            );
    }
    if state.c_FavoriteSource == Some(ESource::Yandex) && state.c_Account.is_none() {
        return pill("connect-yandex", "Войти в Яндекс Музыку", EIcon::Account)
            .on_press(|state: &mut CGlow| state.go(EPage::Settings));
    }
    col()
}

fn favorite_rows(state: &CGlow) -> El {
    col()
        .key("favorite-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            state.c_FavoriteRows.len(),
            TRACK_HEIGHT,
            |state: &CGlow, index| state.c_FavoriteRows[index].key().into(),
            |state: &CGlow, index| track_row(state, &state.c_FavoriteRows[index], false),
        )
        .virtual_rows_version(state.c_FavoritesVersion)
}

pub fn pill(key: &str, title: &str, symbol: EIcon) -> El {
    action(key, title)
        .h(34.0)
        .px(11.0)
        .radius(17.0)
        .fill(color(CONTROL))
        .child(
            row()
                .gap(6.0)
                .items_center()
                .child(icon(symbol, 15.0, SECONDARY))
                .child(label(title, 12.0, 570.0, PRIMARY)),
        )
}

pub fn track_row(state: &CGlow, track: &STrack, is_compact: bool) -> El {
    let height = if is_compact { 52.0 } else { TRACK_HEIGHT };
    let is_current = state
        .track()
        .is_some_and(|current| current.key() == track.key());
    let song = track.clone();
    let heart = track.clone();
    let menu = track.clone();
    let menu_key = format!("more-{}", track.key());
    let is_liked = state.is_liked(track);
    let line = row()
        .key(format!("row-{}", track.key()))
        .w_full()
        .h(height)
        .gap(6.0)
        .items_center()
        .radius(7.0)
        .hover_fill(color(CONTROL))
        .child(track_row_info(track, state, song, is_current));
    let line = if matches!(
        state.c_Page,
        EPage::Favorites | EPage::Library | EPage::Recents
    ) {
        let duration = if track.duration > 0.0 {
            time_label(track.duration)
        } else {
            "—".into()
        };
        line.child(track_source(track.source))
            .child(time(duration, MUTED).w(36.0))
    } else {
        line
    };
    line.child(
        glyph(
            "like",
            "Любимые",
            if is_liked {
                EIcon::HeartFilled
            } else {
                EIcon::Heart
            },
            false,
        )
        .size(28.0, 28.0)
        .on_press(move |state: &mut CGlow| state.toggle_like(heart.clone())),
    )
    .child(track_menu_button(&menu_key, menu, false).size(28.0, 28.0))
}

fn track_source(source: ESource) -> El {
    row()
        .w(120.0)
        .gap(4.0)
        .items_center()
        .child(source_icon(source, 18.0))
        .child(label(source.label(), 11.0, 480.0, SECONDARY).truncate())
}

fn source_icon(source: ESource, size: f32) -> El {
    let (symbol, ink) = match source {
        ESource::Yandex => (EIcon::Yandex, YANDEX_INK),
        ESource::YouTube => (EIcon::YouTube, YOUTUBE_INK),
        ESource::Local => (EIcon::File, MUTED),
    };
    icon(symbol, size, ink)
}

fn track_row_info(track: &STrack, state: &CGlow, target: STrack, is_current: bool) -> El {
    action("select", &track.title)
        .h(44.0)
        .grow(1.0)
        .min_w(0.0)
        .items_start()
        .on_press(move |state: &mut CGlow| state.play_track(target.clone()))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(track_cover(state, track, 40.0))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(track_title(
                            state,
                            track,
                            12.5,
                            if is_current { 650.0 } else { 560.0 },
                        ))
                        .child(label(track.artist.clone(), 11.5, 440.0, MUTED).truncate()),
                ),
        )
}

pub fn track_title(state: &CGlow, track: &STrack, size: f32, weight: f32) -> El {
    let mut title = row()
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(5.0)
        .child(label(track.title.clone(), size, weight, PRIMARY).truncate());
    let badge = if state.is_playing_original(track) {
        Some((
            EIcon::Original,
            "Воспроизводится оригинальная версия без цензуры",
        ))
    } else if state.has_original_failed(track) {
        Some((
            EIcon::OriginalUnavailable,
            "Не удалось воспроизвести оригинальную версию без цензуры",
        ))
    } else if state.original_for(track).is_some() {
        Some((EIcon::Original, "Доступна оригинальная версия без цензуры"))
    } else {
        None
    };
    if let Some((symbol, meaning)) = badge {
        title = title.child(
            icon(symbol, 14.0, SECONDARY)
                .key("original-version")
                .role("image")
                .label(meaning)
                .help(meaning),
        );
    }
    title
}

fn track_cover(state: &CGlow, track: &STrack, size: f32) -> El {
    artwork(state, track.cover.clone(), size, 6.0)
}

fn artwork(state: &CGlow, cover: Option<String>, size: f32, radius: f32) -> El {
    picture(state, cover.as_deref(), radius)
        .size(size, size)
        .on_visible(move |state: &mut CGlow, is_visible, _| {
            if let Some(cover) = &cover
                && is_visible
            {
                state.request_artwork(cover);
            }
        })
}

pub fn track_menu_button(key: &str, track: STrack, selected: bool) -> El {
    let anchor = key.to_owned();
    glyph(key, "Действия с треком", EIcon::More, selected).on_press_tx(
        move |state: &mut CGlow, tx| {
            state.c_MenuTrack = Some(track.clone());
            state.c_MenuAnchor = Some((
                anchor.clone(),
                tx.press_point()
                    .map(|event| [event.window_x, event.window_y]),
            ));
            state.c_IsTrackMenuOpen = true;
        },
    )
}

pub fn menu_overlay(state: &CGlow) -> El {
    let Some((key, point)) = &state.c_MenuAnchor else {
        return el();
    };
    let mut overlay = el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).child(
        el().w_full()
            .h_full()
            .hit()
            .on_press(|state: &mut CGlow| state.c_IsTrackMenuOpen = false),
    );
    let anchor = if let Some([left, top]) = point {
        overlay = overlay.child(
            el().key("track-menu-point")
                .absolute(*left, *top)
                .size(1.0, 1.0),
        );
        "track-menu-point"
    } else {
        key.as_str()
    };
    overlay.child(menu(state).anchored_fit(anchor, Side::Bottom, Align::End, 7.0))
}

pub fn menu(state: &CGlow) -> El {
    let Some(track) = state.c_MenuTrack.as_ref().or_else(|| state.track()) else {
        return col();
    };
    let next = track.clone();
    let add = track.clone();
    let album = track.clone();
    let author = track.clone();
    let download = track.clone();
    col()
        .key("track-actions")
        .role("menu")
        .hit()
        .w(210.0)
        .padding(8.0)
        .gap(3.0)
        .radius(12.0)
        .fill(color(CONTROL))
        .border(1.0, color(EDGE))
        .shadow(8.0, 28.0, rune::Color::BLACK.alpha(0.38))
        .child(label(track.title.clone(), 13.0, 620.0, PRIMARY).truncate())
        .child(
            menu_action("play-next", "Играть следующим", EIcon::Next).on_press(
                move |state: &mut CGlow| {
                    state.play_next(next.clone());
                    state.c_IsTrackMenuOpen = false;
                },
            ),
        )
        .child(
            menu_action("queue-add", "Добавить в очередь", EIcon::Queue).on_press(
                move |state: &mut CGlow| {
                    state.enqueue(add.clone());
                    state.c_IsTrackMenuOpen = false;
                },
            ),
        )
        .child(
            menu_action("list-add", "Добавить в плейлист", EIcon::Plus).on_press(
                |state: &mut CGlow| {
                    state.c_IsChoosingList = true;
                    state.go(EPage::Playlists);
                },
            ),
        )
        .child(
            menu_action("menu-album", "Открыть альбом", EIcon::Album)
                .on_press(move |state: &mut CGlow| state.open_album(album.clone())),
        )
        .child(
            menu_action("menu-artist", "Открыть исполнителя", EIcon::Account)
                .on_press(move |state: &mut CGlow| state.open_artist(author.clone())),
        )
        .child(
            menu_action("download", "Скачать", EIcon::Download).on_press(
                move |state: &mut CGlow| {
                    state.c_IsTrackMenuOpen = false;
                    state.download_track(download.clone());
                },
            ),
        )
        .child(
            menu_action("menu-close", "Закрыть", EIcon::Close)
                .on_press(|state: &mut CGlow| state.c_IsTrackMenuOpen = false),
        )
}

fn menu_action(key: &str, title: &str, symbol: EIcon) -> El {
    action(key, title)
        .role("menuitem")
        .items_start()
        .px(6.0)
        .h(30.0)
        .w_full()
        .child(
            row()
                .gap(8.0)
                .items_center()
                .child(icon(symbol, 16.0, SECONDARY))
                .child(label(title, 12.0, 520.0, PRIMARY)),
        )
}

fn playlists(state: &CGlow) -> El {
    let title = if state.c_IsChoosingList {
        "Выбрать плейлист"
    } else {
        "Плейлисты"
    };
    let mut page = stack(title).child(
        pill("create-playlist", "Создать плейлист", EIcon::Plus)
            .on_press(|state: &mut CGlow| state.c_IsListFormOpen = true),
    );
    if state.c_IsListFormOpen {
        page = page.child(playlist_form(state));
    }
    page = page.children(
        state
            .c_Lists
            .iter()
            .map(|(name, tracks)| user_playlist(name, tracks.len(), state.c_IsChoosingList)),
    );
    if state.c_IsChoosingList {
        return page.child(
            pill("cancel-choose", "Отмена", EIcon::Close)
                .on_press(|state: &mut CGlow| state.c_IsChoosingList = false),
        );
    }
    if state.c_ArePlaylistsPending {
        page = page.child(label("Загружаем плейлисты Яндекса…", 12.0, 470.0, MUTED));
    } else if let Some(error) = &state.c_PlaylistsError {
        page = page
            .child(label(error.clone(), 12.0, 470.0, MUTED).wrap())
            .child(
                pill("reload-playlists", "Обновить плейлисты", EIcon::Repeat)
                    .on_press(CGlow::refresh_playlists),
            );
    } else if state.c_Playlists.is_empty() && state.c_Lists.is_empty() {
        page = page.child(label("У вас пока нет плейлистов", 12.0, 470.0, MUTED));
    }
    page.children(
        state
            .c_Playlists
            .iter()
            .map(|playlist| yandex_playlist_row(state, playlist)),
    )
}

fn playlist_form(state: &CGlow) -> El {
    row()
        .gap(8.0)
        .child(
            text_input(&state.c_ListName, TextStyle::new(13.0, 500.0))
                .key("playlist-name")
                .label("Название плейлиста")
                .single_line()
                .h(35.0)
                .w(230.0)
                .px(9.0)
                .pt(8.0)
                .radius(7.0)
                .fill(color(CONTROL))
                .color(color(PRIMARY))
                .placeholder("Название", color(MUTED))
                .on_edit(|state: &mut CGlow| &mut state.c_ListName)
                .on_submit(|state: &mut CGlow, _| state.create_playlist()),
        )
        .child(pill("save-playlist", "Создать", EIcon::Check).on_press(CGlow::create_playlist))
}

pub fn user_playlist(name: &str, count: usize, is_choosing: bool) -> El {
    let title = name.to_owned();
    action(&format!("user-{name}"), name)
        .h(42.0)
        .w_full()
        .px(8.0)
        .items_start()
        .on_press(move |state: &mut CGlow| {
            if is_choosing {
                state.add_to_playlist(&title);
            } else {
                state.go(EPage::Playlist(title.clone()));
            }
        })
        .child(
            row()
                .items_center()
                .gap(8.0)
                .child(icon(EIcon::Music, 19.0, SECONDARY))
                .child(label(name, 13.0, 550.0, PRIMARY))
                .child(label(track_count(count), 11.5, 470.0, MUTED)),
        )
}

pub fn yandex_playlist_row(state: &CGlow, playlist: &SYandexPlaylist) -> El {
    let kind = playlist.s_Kind;
    action(&format!("yandex-playlist-{kind}"), &playlist.s_Title)
        .h(48.0)
        .w_full()
        .px(5.0)
        .items_start()
        .on_press(move |state: &mut CGlow| state.open_playlist(kind))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(picture(state, playlist.s_Cover.as_deref(), 5.0).size(36.0, 36.0))
                .child(
                    col()
                        .min_w(0.0)
                        .gap(4.0)
                        .child(label(playlist.s_Title.clone(), 12.5, 550.0, PRIMARY).truncate())
                        .child(label(
                            track_count(playlist.s_TrackCount),
                            11.0,
                            460.0,
                            MUTED,
                        )),
                ),
        )
}

fn track_count(count: usize) -> String {
    let word = if (11..=14).contains(&(count % 100)) {
        "треков"
    } else {
        match count % 10 {
            1 => "трек",
            2..=4 => "трека",
            _ => "треков",
        }
    };
    format!("{count} {word}")
}

fn yandex_playlist(state: &CGlow, kind: u64) -> El {
    let title = state
        .c_Playlists
        .iter()
        .find(|playlist| playlist.s_Kind == kind)
        .map_or("Плейлист Яндекс Музыки", |playlist| {
            playlist.s_Title.as_str()
        });
    if let Some(tracks) = state.c_PlaylistTracks.get(&kind) {
        return songs(state, title, tracks.clone());
    }
    if let Some(error) = state.c_PlaylistErrors.get(&kind) {
        return stack(title)
            .child(label(error.clone(), 13.0, 470.0, MUTED).wrap())
            .child(
                pill("reload-playlist", "Повторить", EIcon::Repeat)
                    .on_press(move |state: &mut CGlow| state.open_playlist(kind)),
            );
    }
    stack(title).child(label("Загружаем треки…", 13.0, 470.0, MUTED))
}

fn browse_entities(state: &CGlow, by_artist: bool) -> El {
    let mut seen = HashSet::new();
    let title = if by_artist {
        "Исполнители"
    } else {
        "Альбомы"
    };
    stack(title).children(state.music().into_iter().filter_map(|track| {
        let name = if by_artist {
            track.artist.clone()
        } else {
            track
                .album_title
                .clone()
                .unwrap_or_else(|| track.title.clone())
        };
        if name.is_empty() || !seen.insert((track.source as u8, name.clone())) {
            return None;
        }
        Some(
            action(&format!("entity-{name}"), &name)
                .h(45.0)
                .w_full()
                .items_start()
                .on_press(move |state: &mut CGlow| {
                    if by_artist {
                        state.open_artist(track.clone());
                    } else {
                        state.open_album(track.clone());
                    }
                })
                .child(
                    row()
                        .gap(8.0)
                        .items_center()
                        .child(icon(
                            if by_artist {
                                EIcon::Account
                            } else {
                                EIcon::Album
                            },
                            18.0,
                            SECONDARY,
                        ))
                        .child(label(name, 14.0, 560.0, PRIMARY)),
                ),
        )
    }))
}

fn album(state: &CGlow) -> El {
    if let Some(message) = detail_problem(state) {
        return message;
    }
    let Some(album) = &state.c_Album else {
        return stack("Альбом");
    };
    songs(state, &album.title, album.tracks.clone())
}

fn artist(state: &CGlow) -> El {
    if let Some(message) = detail_problem(state) {
        return message;
    }
    let Some(artist) = &state.c_Artist else {
        return stack("Исполнитель");
    };
    let mut page = stack(&artist.s_Reference.s_Name);
    for (title, tracks) in [
        ("Популярные", &artist.s_Popular),
        ("Последние", &artist.s_Recent),
        ("Все треки", &artist.s_Catalog.s_Tracks),
    ] {
        if tracks.is_empty() {
            continue;
        }
        page = page
            .child(label(title, 17.0, 620.0, PRIMARY))
            .children(tracks.iter().map(|track| track_row(state, track, false)));
    }
    if artist.s_Catalog.s_Next.is_some() {
        page = page
            .child(pill("more-artist", "Ещё треки", EIcon::Forward).on_press(CGlow::more_artist));
    }
    page
}

fn detail_problem(state: &CGlow) -> Option<El> {
    state
        .c_DetailError
        .as_deref()
        .or_else(|| state.c_IsDetailPending.then_some("Загружаем…"))
        .map(|message| stack(&state.c_DetailTitle).child(label(message, 13.0, 480.0, MUTED)))
}

fn settings(state: &CGlow) -> El {
    let mut page = stack("Настройки")
        .child(crate::state::update::settings(state))
        .child(label("Яндекс Музыка", 17.0, 620.0, PRIMARY))
        .child(account(state))
        .child(label("Оригинальные версии", 17.0, 620.0, PRIMARY))
        .child(
            pill(
                "toggle-originals",
                if state.c_AreOriginalsDisabled {
                    "Включить версии без цензуры"
                } else {
                    "Выключить версии без цензуры"
                },
                EIcon::Original,
            )
            .on_press(CGlow::toggle_originals),
        )
        .child(label("Локальная музыка", 17.0, 620.0, PRIMARY))
        .child(pill("choose-files", "Добавить файлы", EIcon::Plus).on_press_tx(CGlow::import_files))
        .child(label("Анимации", 17.0, 620.0, PRIMARY))
        .child(
            pill(
                "reduce-motion",
                if state.c_IsReducedMotion {
                    "Включить движение"
                } else {
                    "Уменьшить движение"
                },
                EIcon::Wave,
            )
            .on_press(|state: &mut CGlow| state.c_IsReducedMotion = !state.c_IsReducedMotion),
        );
    if state.c_Status.is_some() {
        page = page.child(
            label(
                state.c_Status.clone().unwrap_or_default(),
                12.0,
                470.0,
                MUTED,
            )
            .wrap(),
        );
    }
    page
}

fn account(state: &CGlow) -> El {
    let mut pane = col().w_full().gap(9.0);
    if let Some(error) = &state.c_LoginError {
        pane = pane.child(label(error.clone(), 12.0, 500.0, SECONDARY).wrap());
    }
    if let Some(account) = &state.c_Account {
        return pane.child(
            row()
                .gap(10.0)
                .items_center()
                .child(label(account.login.clone(), 13.0, 570.0, PRIMARY))
                .child(pill("logout", "Выйти", EIcon::Close).on_press(CGlow::sign_out)),
        );
    }
    if state.c_IsSigningIn {
        return pane.child(device_login_status(state));
    }
    pane.child(
        row()
            .gap(8.0)
            .child(
                pill("device-login", "Войти по коду", EIcon::Account)
                    .on_press_tx(CGlow::start_device_login),
            )
            .child(
                pill("import-yandex", "Подключить настройки Яндекса", EIcon::File)
                    .on_press_tx(CGlow::choose_auth_config),
            ),
    )
    .child(token_login(state))
}

fn device_login_status(state: &CGlow) -> El {
    let cancel = pill("cancel-login", "Отменить", EIcon::Close).on_press(CGlow::cancel_login);
    let Some((code, _)) = &state.c_LoginCode else {
        return row()
            .gap(10.0)
            .items_center()
            .child(label(
                "Подключаемся к Яндекс Музыке…",
                12.0,
                470.0,
                SECONDARY,
            ))
            .child(cancel);
    };
    let copy = code.clone();
    col()
        .w_full()
        .gap(8.0)
        .child(label(
            "Введите код в браузере и подтвердите вход",
            13.0,
            480.0,
            SECONDARY,
        ))
        .child(
            label(code.clone(), 26.0, 650.0, PRIMARY)
                .font(TextStyle::new(26.0, 650.0).features("'tnum' 1")),
        )
        .child(
            row()
                .gap(8.0)
                .child(
                    pill("copy-code", "Копировать код", EIcon::File)
                        .on_press_tx(move |_: &mut CGlow, tx| tx.copy(copy.clone())),
                )
                .child(
                    pill("open-device-page", "Открыть Яндекс", EIcon::Forward)
                        .on_press_tx(CGlow::open_device_page),
                )
                .child(cancel),
        )
}

fn token_login(state: &CGlow) -> El {
    row()
        .gap(8.0)
        .child(
            text_input(&state.c_Token, TextStyle::new(13.0, 480.0))
                .key("yandex-token")
                .label("OAuth-токен Яндекс Музыки")
                .single_line()
                .secure()
                .w(280.0)
                .h(35.0)
                .px(9.0)
                .pt(8.0)
                .radius(7.0)
                .fill(color(CONTROL))
                .color(color(PRIMARY))
                .placeholder("OAuth-токен", color(MUTED))
                .on_edit(|state: &mut CGlow| &mut state.c_Token)
                .on_submit(|state: &mut CGlow, _: &mut Tx| state.sign_in()),
        )
        .child(pill("signin", "Войти с токеном", EIcon::Account).on_press(CGlow::sign_in))
}

pub fn queue_line(state: &CGlow, index: usize, track: &STrack) -> El {
    queue_track(state, &format!("queued-{index}"), track)
        .w_full()
        .on_press(move |state: &mut CGlow| state.select_queue(index))
}

pub fn manual_line(state: &CGlow, index: usize, track: &STrack) -> El {
    row()
        .w_full()
        .items_center()
        .gap(4.0)
        .child(
            queue_track(state, &format!("manual-{index}"), track)
                .grow(1.0)
                .min_w(0.0)
                .on_press(move |state: &mut CGlow| state.select_manual(index)),
        )
        .child(
            glyph(
                &format!("remove-queued-{index}"),
                &format!("Убрать «{}» из очереди", track.title),
                EIcon::Close,
                false,
            )
            .size(22.0, 25.0)
            .on_press(move |state: &mut CGlow| state.remove_queued(index)),
        )
}

fn queue_track(state: &CGlow, key: &str, track: &STrack) -> El {
    action(key, &track.title).h(46.0).items_start().child(
        row()
            .w_full()
            .items_center()
            .gap(8.0)
            .child(track_cover(state, track, 38.0))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(4.0)
                    .child(label(track.title.clone(), 12.0, 570.0, PRIMARY).truncate())
                    .child(label(track.artist.clone(), 11.0, 470.0, MUTED).truncate()),
            )
            .child(time(time_label(track.duration), SECONDARY)),
    )
}
