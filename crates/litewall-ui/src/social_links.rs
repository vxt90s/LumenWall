//! Central, immutable registry for the official social profiles.
//!
//! This is the single source of truth for profile names, handles and URLs.
//! The UI maps `platform` to a monochrome icon; the registry stores no icons.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SocialPlatform {
    Github,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SocialLink {
    pub platform: SocialPlatform,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub url: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WallpaperSource {
    pub name: &'static str,
    pub subtitle: &'static str,
    pub url: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SupportLink {
    pub name: &'static str,
    pub label: &'static str,
    pub subtitle: &'static str,
    pub url: &'static str,
}

pub const SUPPORT_LINK: SupportLink = SupportLink {
    name: "Support LumenWall",
    label: "Support",
    subtitle: "github.com/vxt90s/LumenWall",
    url: "https://github.com/vxt90s/LumenWall",
};

pub struct WallpaperSources;

impl WallpaperSources {
    #[allow(non_upper_case_globals)]
    pub const all: [WallpaperSource; 2] = [
        WallpaperSource {
            name: "WallpaperWaves",
            subtitle: "wallpaperwaves.com",
            url: "https://wallpaperwaves.com/",
        },
        WallpaperSource {
            name: "MotionBGs",
            subtitle: "motionbgs.com",
            url: "https://motionbgs.com/",
        },
    ];
}

pub struct SocialLinks;

impl SocialLinks {
    #[allow(non_upper_case_globals)]
    pub const all: [SocialLink; 1] = [
        SocialLink {
            platform: SocialPlatform::Github,
            name: "GitHub",
            subtitle: "@vxt90s",
            url: "https://github.com/vxt90s",
        },
    ];

    #[cfg(test)]
    pub fn find(platform: SocialPlatform) -> Option<&'static SocialLink> {
        Self::all.iter().find(|link| link.platform == platform)
    }
}

#[cfg(test)]
mod tests {
    use super::{SocialLink, SocialLinks, SUPPORT_LINK, WallpaperSources};

    #[test]
    fn registry_has_official_github_profile() {
        assert_eq!(SocialLinks::all.len(), 1);
        let link = SocialLinks::all[0];
        assert_eq!(link.name, "GitHub");
        assert_eq!(link.subtitle, "@vxt90s");
        assert_eq!(link.url, "https://github.com/vxt90s");
    }

    #[test]
    fn registry_is_immutable_by_construction_and_find_is_consistent() {
        let copy: [SocialLink; 1] = SocialLinks::all;
        assert_eq!(copy, SocialLinks::all);
        for link in SocialLinks::all {
            assert_eq!(SocialLinks::find(link.platform), Some(&link));
        }
    }

    #[test]
    fn every_profile_url_passes_the_external_link_guard() {
        for link in SocialLinks::all {
            assert!(litewall_core::build::safe_link(link.url), "{}", link.url);
        }
    }

    #[test]
    fn wallpaper_download_sources_are_exact_and_safe() {
        assert_eq!(WallpaperSources::all.len(), 2);
        assert_eq!(
            WallpaperSources::all[0].url,
            "https://wallpaperwaves.com/"
        );
        assert_eq!(WallpaperSources::all[1].url, "https://motionbgs.com/");
        for src in WallpaperSources::all {
            assert!(litewall_core::build::safe_link(src.url), "{}", src.url);
        }
        assert_ne!(WallpaperSources::all[0].url, WallpaperSources::all[1].url);
    }

    #[test]
    fn support_link_is_exact_safe_and_separate_from_social_links() {
        assert_eq!(SUPPORT_LINK.url, "https://github.com/vxt90s/LumenWall");
        assert!(litewall_core::build::safe_link(SUPPORT_LINK.url));
        assert!(!SocialLinks::all.iter().any(|link| link.url == SUPPORT_LINK.url));
    }
}
