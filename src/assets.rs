//! Asset source: GPUI Kit's default component icons plus the extra Lucide icons
//! symphh uses. Add an icon here before using it, or it renders blank.

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

gpui_kit::assets::icon_assets!(
    MusicIcons,
    [
        House,
        Disc3,
        MicVocal,
        Server,
        HardDrive,
        SkipBack,
        SkipForward,
        Shuffle,
        Repeat,
        Repeat1,
        Timer,
        Volume1,
        Volume2,
        VolumeX,
        Gauge,
        ListStart,
        ListPlus,
        ListX,
        TextQuote,
        AudioLines,
        Maximize2,
        Minimize2,
        // The credits of the About page.
        Apple,
        Brain,
        Images,
        Github,
        AppWindow,
        Blocks,
        Shapes,
        AudioWaveform,
        Tags,
        Scissors,
        BookA,
        WholeWord,
        Palette,
        KeyboardMusic,
        Coffee,
        Globe,
        Type,
        ALargeSmall,
        Sailboat,
        Fish,
        Music4,
        LayoutDashboard,
        Headphones,
        Users,
        Download,
        Cog,
        Languages,
        ListMusic,
        Music,
        LayoutGrid,
        List,
        Lock,
        LockOpen,
        RefreshCw,
        RotateCcw,
        SlidersHorizontal,
        Sparkles,
        FileMusic,
        Info,
        Speaker,
        FolderOpen,
        Trash,
    ]
);

/// The marks of those the About page thanks, by file name. Each is listed
/// here to be bundled; where each came from is in `assets/credits/README.md`.
macro_rules! credit_marks {
    ($($name:literal),* $(,)?) => {
        fn credit_mark(name: &str) -> Option<&'static [u8]> {
            match name {
                $($name => Some(include_bytes!(concat!("../assets/credits/", $name)).as_slice()),)*
                _ => None,
            }
        }
    };
}

credit_marks![
    "apple-music.png",
    "feishin.png",
    "github.png",
    "google-fonts.png",
    "gpui-kit.png",
    "gpui.png",
    "jellyfin.png",
    "lindera.png",
    "lrclib.png",
    "lucide.png",
    "musicbrainz.png",
    "mymemory.png",
    "navidrome.png",
    "ncs.png",
    "rodio.png",
    "rust.png",
    "sudachidict.png",
    "symfonium.png",
];

pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        // The app's own mark, drawn in one colour so the theme can tint it.
        if path == "icons/symphh.svg" {
            return Ok(Some(Cow::Borrowed(include_bytes!("../assets/icons/symphh.svg"))));
        }
        if let Some(name) = path.strip_prefix("credits/") {
            return Ok(credit_mark(name).map(Cow::Borrowed));
        }
        if let Some(bytes) = MusicIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(MusicIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}
