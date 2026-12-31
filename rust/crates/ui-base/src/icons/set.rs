use super::{IconProps, draw};
use dioxus::prelude::*;

icon! { Activity "lucide lucide-activity"
        path { d: "M22 12h-2.48a2 2 0 0 0-1.93 1.46l-2.35 8.36a.25.25 0 0 1-.48 0L9.24 2.18a.25.25 0 0 0-.48 0l-2.35 8.36A2 2 0 0 1 4.49 12H2" }
}

icon! { AlertCircle "lucide lucide-circle-exclamation-point lucide-alert-circle lucide-circle-alert"
        circle { cx: "12", cy: "12", r: "10" }
        line { x1: "12", x2: "12", y1: "8", y2: "12" }
        line { x1: "12", x2: "12.01", y1: "16", y2: "16" }
}

icon! { AlertTriangle "lucide lucide-triangle-exclamation-point lucide-alert-triangle lucide-triangle-alert"
        path { d: "m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3" }
        path { d: "M12 9v4" }
        path { d: "M12 17h.01" }
}

icon! { AlignLeft "lucide lucide-text-align-start lucide-text lucide-align-left"
        path { d: "M21 5H3" }
        path { d: "M15 12H3" }
        path { d: "M17 19H3" }
}

icon! { Archive "lucide lucide-archive"
        rect { width: "20", height: "5", x: "2", y: "3", rx: "1" }
        path { d: "M4 8v11a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8" }
        path { d: "M10 12h4" }
}

icon! { ArchiveRestore "lucide lucide-archive-arrow-up lucide-archive-restore"
        rect { width: "20", height: "5", x: "2", y: "3", rx: "1" }
        path { d: "M4 8v11a2 2 0 0 0 2 2h2" }
        path { d: "M20 8v11a2 2 0 0 1-2 2h-2" }
        path { d: "m9 15 3-3 3 3" }
        path { d: "M12 12v9" }
}

icon! { ArrowDown "lucide lucide-arrow-down"
        path { d: "M12 5v14" }
        path { d: "m19 12-7 7-7-7" }
}

icon! { ArrowDownToLine "lucide lucide-arrow-down-to-line"
        path { d: "M12 17V3" }
        path { d: "m6 11 6 6 6-6" }
        path { d: "M19 21H5" }
}

icon! { ArrowLeft "lucide lucide-arrow-left"
        path { d: "m12 19-7-7 7-7" }
        path { d: "M19 12H5" }
}

icon! { ArrowLeftRight "lucide lucide-arrow-left-right"
        path { d: "M8 3 4 7l4 4" }
        path { d: "M4 7h16" }
        path { d: "m16 21 4-4-4-4" }
        path { d: "M20 17H4" }
}

icon! { ArrowRight "lucide lucide-arrow-right"
        path { d: "M5 12h14" }
        path { d: "m12 5 7 7-7 7" }
}

icon! { ArrowRightLeft "lucide lucide-arrow-right-left"
        path { d: "m16 3 4 4-4 4" }
        path { d: "M20 7H4" }
        path { d: "m8 21-4-4 4-4" }
        path { d: "M4 17h16" }
}

icon! { ArrowUp "lucide lucide-arrow-up"
        path { d: "m5 12 7-7 7 7" }
        path { d: "M12 19V5" }
}

icon! { AtSign "lucide lucide-at-sign"
        circle { cx: "12", cy: "12", r: "4" }
        path { d: "M16 8v5a3 3 0 0 0 6 0v-1a10 10 0 1 0-4 8" }
}

icon! { AudioLines "lucide lucide-audio-lines"
        path { d: "M2 10v3" }
        path { d: "M6 6v11" }
        path { d: "M10 3v18" }
        path { d: "M14 8v7" }
        path { d: "M18 5v13" }
        path { d: "M22 10v3" }
}

icon! { Ban "lucide lucide-ban"
        circle { cx: "12", cy: "12", r: "10" }
        path { d: "M4.929 4.929 19.07 19.071" }
}

icon! { Bell "lucide lucide-bell"
        path { d: "M10.268 21a2 2 0 0 0 3.464 0" }
        path { d: "M3.262 15.326A1 1 0 0 0 4 17h16a1 1 0 0 0 .74-1.673C19.41 13.956 18 12.499 18 8A6 6 0 0 0 6 8c0 4.499-1.411 5.956-2.738 7.326" }
}

icon! { BellOff "lucide lucide-bell-off"
        path { d: "M10.268 21a2 2 0 0 0 3.464 0" }
        path { d: "M17 17H4a1 1 0 0 1-.74-1.673C4.59 13.956 6 12.499 6 8a6 6 0 0 1 .258-1.742" }
        path { d: "m2 2 20 20" }
        path { d: "M8.668 3.01A6 6 0 0 1 18 8c0 2.687.77 4.653 1.707 6.05" }
}

icon! { BellRing "lucide lucide-bell-ring"
        path { d: "M10.268 21a2 2 0 0 0 3.464 0" }
        path { d: "M22 8c0-2.3-.8-4.3-2-6" }
        path { d: "M3.262 15.326A1 1 0 0 0 4 17h16a1 1 0 0 0 .74-1.673C19.41 13.956 18 12.499 18 8A6 6 0 0 0 6 8c0 4.499-1.411 5.956-2.738 7.326" }
        path { d: "M4 2C2.8 3.7 2 5.7 2 8" }
}

icon! { Blocks "lucide lucide-blocks"
        path { d: "M10 22V7a1 1 0 0 0-1-1H4a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-5a1 1 0 0 0-1-1H2" }
        rect { x: "14", y: "2", width: "8", height: "8", rx: "1" }
}

icon! { BookMarked "lucide lucide-book-bookmark lucide-book-marked"
        path { d: "M10 2v7.751a.25.25 0 00.407.195l2.28-1.834a.5.5 0 01.627 0l2.28 1.834A.25.25 0 0016 9.751V2" }
        path { d: "M4 19.5v-15A2.5 2.5 0 016.5 2H19a1 1 0 011 1v18a1 1 0 01-1 1H6.5a1 1 0 010-5H20" }
}

icon! { BookOpen "lucide lucide-book-open"
        path { d: "M12 5v16" }
        path { d: "M20.001 19A2 2 0 0022 17V5a2 2 0 00-1.999-2L16 3.002A5 5 0 0012 5a5 5 0 00-4-2H4a2 2 0 00-2 2v12a2 2 0 001.999 2H8a5 5 0 014 2 5 5 0 014-2z" }
}

icon! { Bot "lucide lucide-bot"
        path { d: "M12 8V4H8" }
        rect { width: "16", height: "12", x: "4", y: "8", rx: "2" }
        path { d: "M2 14h2" }
        path { d: "M20 14h2" }
        path { d: "M15 13v2" }
        path { d: "M9 13v2" }
}

icon! { Brain "lucide lucide-brain"
        path { d: "M12 18V5" }
        path { d: "M15 13a4.17 4.17 0 01-3-4 4.17 4.17 0 01-3 4" }
        path { d: "M17.707 6.294A3 3 0 1012 5a3 3 0 10-5.707 1.294" }
        path { d: "M17.996 5.125a4 4 0 012.526 5.77" }
        path { d: "M18 18a4 4 0 002-7.465" }
        path { d: "M19.967 17.482a4 4 0 11-7.967.517 4 4 0 11-7.967-.517" }
        path { d: "M6 18a4 4 0 01-2-7.465" }
        path { d: "M6.004 5.125a4 4 0 00-2.526 5.77" }
}

icon! { Brush "lucide lucide-brush"
        path { d: "m11 10 3 3" }
        path { d: "M6.5 21A3.5 3.5 0 1 0 3 17.5a2.62 2.62 0 0 1-.708 1.792A1 1 0 0 0 3 21z" }
        path { d: "M9.969 17.031 21.378 5.624a1 1 0 0 0-3.002-3.002L6.967 14.031" }
}

icon! { Bug "lucide lucide-bug"
        path { d: "M12 20v-9" }
        path { d: "M14 7a4 4 0 0 1 4 4v3a6 6 0 0 1-12 0v-3a4 4 0 0 1 4-4z" }
        path { d: "M14.12 3.88 16 2" }
        path { d: "M21 21a4 4 0 0 0-3.81-4" }
        path { d: "M21 5a4 4 0 0 1-3.55 3.97" }
        path { d: "M22 13h-4" }
        path { d: "M3 21a4 4 0 0 1 3.81-4" }
        path { d: "M3 5a4 4 0 0 0 3.55 3.97" }
        path { d: "M6 13H2" }
        path { d: "m8 2 1.88 1.88" }
        path { d: "M9 7.13V6a3 3 0 1 1 6 0v1.13" }
}

icon! { Calendar "lucide lucide-calendar"
        path { d: "M8 2v3" }
        path { d: "M16 2v3" }
        rect { x: "3", y: "3", width: "18", height: "18", rx: "2" }
        path { d: "M3 9h18" }
}

icon! { CalendarDays "lucide lucide-calendar-days"
        path { d: "M8 2v3" }
        path { d: "M16 2v3" }
        rect { x: "3", y: "3", width: "18", height: "18", rx: "2" }
        path { d: "M3 9h18" }
        path { d: "M8 13h.01" }
        path { d: "M12 13h.01" }
        path { d: "M16 13h.01" }
        path { d: "M8 17h.01" }
        path { d: "M12 17h.01" }
        path { d: "M16 17h.01" }
}

icon! { CalendarSearch "lucide lucide-calendar-search"
        path { d: "M16 2v3" }
        path { d: "M21 10.69V5a2 2 0 00-2-2H5a2 2 0 00-2 2v14a2 2 0 002 2h7.25" }
        path { d: "m22 21-1.875-1.875" }
        path { d: "M3 9h18" }
        path { d: "M8 2v3" }
        circle { cx: "18", cy: "17", r: "3" }
}

icon! { Camera "lucide lucide-camera"
        path { d: "M13.997 4a2 2 0 0 1 1.76 1.05l.486.9A2 2 0 0 0 18.003 7H20a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V9a2 2 0 0 1 2-2h1.997a2 2 0 0 0 1.759-1.048l.489-.904A2 2 0 0 1 10.004 4z" }
        circle { cx: "12", cy: "13", r: "3" }
}

icon! { ChartColumn "lucide lucide-chart-column lucide-bar-chart-3"
        path { d: "M3 3v16a2 2 0 0 0 2 2h16" }
        path { d: "M18 17V9" }
        path { d: "M13 17V5" }
        path { d: "M8 17v-3" }
}

icon! { Check "lucide lucide-check"
        path { d: "M20 6 9 17l-5-5" }
}

icon! { ChevronDown "lucide lucide-chevron-down"
        path { d: "m6 9 6 6 6-6" }
}

icon! { ChevronLeft "lucide lucide-chevron-left"
        path { d: "m15 18-6-6 6-6" }
}

icon! { ChevronRight "lucide lucide-chevron-right"
        path { d: "m9 18 6-6-6-6" }
}

icon! { ChevronUp "lucide lucide-chevron-up"
        path { d: "m18 15-6-6-6 6" }
}

icon! { Circle "lucide lucide-circle"
        circle { cx: "12", cy: "12", r: "10" }
}

icon! { CircleCheck "lucide lucide-circle-check lucide-check-circle-2"
        circle { cx: "12", cy: "12", r: "10" }
        path { d: "m16 9-5.5 5.5L8 12" }
}

icon! { CircleDashed "lucide lucide-circle-dashed"
        path { d: "M10.1 2.182a10 10 0 0 1 3.8 0" }
        path { d: "M13.9 21.818a10 10 0 0 1-3.8 0" }
        path { d: "M17.609 3.721a10 10 0 0 1 2.69 2.7" }
        path { d: "M2.182 13.9a10 10 0 0 1 0-3.8" }
        path { d: "M20.279 17.609a10 10 0 0 1-2.7 2.69" }
        path { d: "M21.818 10.1a10 10 0 0 1 0 3.8" }
        path { d: "M3.721 6.391a10 10 0 0 1 2.7-2.69" }
        path { d: "M6.391 20.279a10 10 0 0 1-2.69-2.7" }
}

icon! { CircleMinus "lucide lucide-circle-minus lucide-minus-circle"
        circle { cx: "12", cy: "12", r: "10" }
        path { d: "M8 12h8" }
}

icon! { CircleSlash "lucide lucide-circle-slash"
        circle { cx: "12", cy: "12", r: "10" }
        line { x1: "9", x2: "15", y1: "15", y2: "9" }
}

icon! { CircleStop "lucide lucide-circle-stop lucide-stop-circle"
        circle { cx: "12", cy: "12", r: "10" }
        rect { x: "9", y: "9", width: "6", height: "6", rx: "1" }
}

icon! { CircleX "lucide lucide-circle-x lucide-x-circle"
        circle { cx: "12", cy: "12", r: "10" }
        path { d: "m15 9-6 6" }
        path { d: "m9 9 6 6" }
}

icon! { ClipboardList "lucide lucide-clipboard-list"
        rect { width: "8", height: "4", x: "8", y: "2", rx: "1", ry: "1" }
        path { d: "M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2" }
        path { d: "M12 11h4" }
        path { d: "M12 16h4" }
        path { d: "M8 11h.01" }
        path { d: "M8 16h.01" }
}

icon! { Clock "lucide lucide-clock"
        circle { cx: "12", cy: "12", r: "10" }
        path { d: "M12 6v6l4 2" }
}

icon! { CloudOff "lucide lucide-cloud-off"
        path { d: "M10.94 5.274A7 7 0 0 1 15.71 10h1.79a4.5 4.5 0 0 1 4.222 6.057" }
        path { d: "M18.796 18.81A4.5 4.5 0 0 1 17.5 19H9A7 7 0 0 1 5.79 5.78" }
        path { d: "m2 2 20 20" }
}

icon! { Code "lucide lucide-code"
        path { d: "m16 18 6-6-6-6" }
        path { d: "m8 6-6 6 6 6" }
}

icon! { Copy "lucide lucide-copy"
        rect { width: "14", height: "14", x: "8", y: "8", rx: "2", ry: "2" }
        path { d: "M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2" }
}

icon! { CornerDownLeft "lucide lucide-corner-down-left"
        path { d: "M20 4v7a4 4 0 0 1-4 4H4" }
        path { d: "m9 10-5 5 5 5" }
}

icon! { CornerDownRight "lucide lucide-corner-down-right"
        path { d: "m15 10 5 5-5 5" }
        path { d: "M4 4v7a4 4 0 0 0 4 4h12" }
}

icon! { Crosshair "lucide lucide-crosshair"
        circle { cx: "12", cy: "12", r: "10" }
        line { x1: "22", x2: "18", y1: "12", y2: "12" }
        line { x1: "6", x2: "2", y1: "12", y2: "12" }
        line { x1: "12", x2: "12", y1: "6", y2: "2" }
        line { x1: "12", x2: "12", y1: "22", y2: "18" }
}

icon! { Download "lucide lucide-download"
        path { d: "M12 15V3" }
        path { d: "M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" }
        path { d: "m7 10 5 5 5-5" }
}

icon! { Ellipsis "lucide lucide-ellipsis lucide-more-horizontal"
        circle { cx: "12", cy: "12", r: "1" }
        circle { cx: "19", cy: "12", r: "1" }
        circle { cx: "5", cy: "12", r: "1" }
}

icon! { ExternalLink "lucide lucide-external-link"
        path { d: "M15 3h6v6" }
        path { d: "M10 14 21 3" }
        path { d: "M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6" }
}

icon! { File "lucide lucide-file"
        path { d: "M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z" }
        path { d: "M14 2v5a1 1 0 0 0 1 1h5" }
}

icon! { FileCode "lucide lucide-file-code"
        path { d: "M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z" }
        path { d: "M14 2v5a1 1 0 0 0 1 1h5" }
        path { d: "M10 12.5 8 15l2 2.5" }
        path { d: "m14 12.5 2 2.5-2 2.5" }
}

icon! { FileDiff "lucide lucide-file-diff"
        path { d: "M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z" }
        path { d: "M9 10h6" }
        path { d: "M12 13V7" }
        path { d: "M9 17h6" }
}

icon! { FilePen "lucide lucide-file-pen lucide-file-edit"
        path { d: "M12.659 22H18a2 2 0 0 0 2-2V8a2.4 2.4 0 0 0-.706-1.706l-3.588-3.588A2.4 2.4 0 0 0 14 2H6a2 2 0 0 0-2 2v9.34" }
        path { d: "M14 2v5a1 1 0 0 0 1 1h5" }
        path { d: "M10.378 12.622a1 1 0 0 1 3 3.003L8.36 20.637a2 2 0 0 1-.854.506l-2.867.837a.5.5 0 0 1-.62-.62l.836-2.869a2 2 0 0 1 .506-.853z" }
}

icon! { FileQuestion "lucide lucide-file-question-mark lucide-file-question"
        path { d: "M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z" }
        path { d: "M9 9.5a3 2.5 0 016 0c0 2-2 2-3 3.5" }
        path { d: "M12 17h.01" }
}

icon! { FileText "lucide lucide-file-text"
        path { d: "M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z" }
        path { d: "M14 2v5a1 1 0 0 0 1 1h5" }
        path { d: "M10 9H8" }
        path { d: "M16 13H8" }
        path { d: "M16 17H8" }
}

icon! { FileUp "lucide lucide-file-up"
        path { d: "M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z" }
        path { d: "M14 2v5a1 1 0 0 0 1 1h5" }
        path { d: "M12 12v6" }
        path { d: "m15 15-3-3-3 3" }
}

icon! { Files "lucide lucide-files"
        path { d: "M15 2h-4a2 2 0 0 0-2 2v11a2 2 0 0 0 2 2h8a2 2 0 0 0 2-2V8" }
        path { d: "M16.706 2.706A2.4 2.4 0 0 0 15 2v5a1 1 0 0 0 1 1h5a2.4 2.4 0 0 0-.706-1.706z" }
        path { d: "M5 7a2 2 0 0 0-2 2v11a2 2 0 0 0 2 2h8a2 2 0 0 0 1.732-1" }
}

icon! { Folder "lucide lucide-folder"
        path { d: "M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z" }
}

icon! { FolderGit2 "lucide lucide-folder-git-2"
        path { d: "M18 19a5 5 0 0 1-5-5v8" }
        path { d: "M9 20H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H20a2 2 0 0 1 2 2v5" }
        circle { cx: "13", cy: "12", r: "2" }
        circle { cx: "20", cy: "19", r: "2" }
}

icon! { FolderOpen "lucide lucide-folder-open"
        path { d: "m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2" }
}

icon! { FolderPlus "lucide lucide-folder-plus"
        path { d: "M12 10v6" }
        path { d: "M9 13h6" }
        path { d: "M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z" }
}

icon! { FolderTree "lucide lucide-folder-tree"
        path { d: "M20 10a1 1 0 0 0 1-1V6a1 1 0 0 0-1-1h-2.5a1 1 0 0 1-.8-.4l-.9-1.2A1 1 0 0 0 15 3h-2a1 1 0 0 0-1 1v5a1 1 0 0 0 1 1Z" }
        path { d: "M20 21a1 1 0 0 0 1-1v-3a1 1 0 0 0-1-1h-2.9a1 1 0 0 1-.88-.55l-.42-.85a1 1 0 0 0-.92-.6H13a1 1 0 0 0-1 1v5a1 1 0 0 0 1 1Z" }
        path { d: "M3 5a2 2 0 0 0 2 2h3" }
        path { d: "M3 3v13a2 2 0 0 0 2 2h3" }
}

icon! { FolderX "lucide lucide-folder-x"
        path { d: "M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z" }
        path { d: "m9.5 10.5 5 5" }
        path { d: "m14.5 10.5-5 5" }
}

icon! { GitBranch "lucide lucide-git-branch"
        path { d: "M15 6a9 9 0 0 0-9 9V3" }
        circle { cx: "18", cy: "6", r: "3" }
        circle { cx: "6", cy: "18", r: "3" }
}

icon! { GitCommitHorizontal "lucide lucide-git-commit-horizontal lucide-git-commit"
        circle { cx: "12", cy: "12", r: "3" }
        line { x1: "3", x2: "9", y1: "12", y2: "12" }
        line { x1: "15", x2: "21", y1: "12", y2: "12" }
}

icon! { GitFork "lucide lucide-git-fork"
        circle { cx: "12", cy: "18", r: "3" }
        circle { cx: "6", cy: "6", r: "3" }
        circle { cx: "18", cy: "6", r: "3" }
        path { d: "M18 9v2c0 .6-.4 1-1 1H7c-.6 0-1-.4-1-1V9" }
        path { d: "M12 12v3" }
}

icon! { GitPullRequest "lucide lucide-git-pull-request"
        circle { cx: "18", cy: "18", r: "3" }
        circle { cx: "6", cy: "6", r: "3" }
        path { d: "M13 6h3a2 2 0 0 1 2 2v7" }
        line { x1: "6", x2: "6", y1: "9", y2: "21" }
}

icon! { Globe "lucide lucide-globe"
        circle { cx: "12", cy: "12", r: "10" }
        path { d: "M12 2a14.5 14.5 0 0 0 0 20 14.5 14.5 0 0 0 0-20" }
        path { d: "M2 12h20" }
}

icon! { GripVertical "lucide lucide-grip-vertical"
        circle { cx: "9", cy: "12", r: "1" }
        circle { cx: "9", cy: "5", r: "1" }
        circle { cx: "9", cy: "19", r: "1" }
        circle { cx: "15", cy: "12", r: "1" }
        circle { cx: "15", cy: "5", r: "1" }
        circle { cx: "15", cy: "19", r: "1" }
}

icon! { Hand "lucide lucide-hand"
        path { d: "M18 11V6a2 2 0 0 0-2-2a2 2 0 0 0-2 2" }
        path { d: "M14 10V4a2 2 0 0 0-2-2a2 2 0 0 0-2 2v2" }
        path { d: "M10 10.5V6a2 2 0 0 0-2-2a2 2 0 0 0-2 2v8" }
        path { d: "M18 8a2 2 0 1 1 4 0v6a8 8 0 0 1-8 8h-2c-2.8 0-4.5-.86-5.99-2.34l-3.6-3.6a2 2 0 0 1 2.83-2.82L7 15" }
}

icon! { History "lucide lucide-rotate-ccw-clock lucide-history"
        path { d: "M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8" }
        path { d: "M3 3v5h5" }
        path { d: "M12 7v5l4 2" }
}

icon! { Image "lucide lucide-image"
        rect { width: "18", height: "18", x: "3", y: "3", rx: "2", ry: "2" }
        circle { cx: "9", cy: "9", r: "2" }
        path { d: "m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21" }
}

icon! { Info "lucide lucide-info"
        circle { cx: "12", cy: "12", r: "10" }
        path { d: "M12 16v-4" }
        path { d: "M12 8h.01" }
}

icon! { KeyRound "lucide lucide-key-round"
        path { d: "M2.586 17.414A2 2 0 0 0 2 18.828V21a1 1 0 0 0 1 1h3a1 1 0 0 0 1-1v-1a1 1 0 0 1 1-1h1a1 1 0 0 0 1-1v-1a1 1 0 0 1 1-1h.172a2 2 0 0 0 1.414-.586l.814-.814a6.5 6.5 0 1 0-4-4z" }
        circle { cx: "16.5", cy: "7.5", r: ".5", fill: "currentColor" }
}

icon! { Layers "lucide lucide-layers lucide-layers-3"
        path { d: "M12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83z" }
        path { d: "M2 12a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 12" }
        path { d: "M2 17a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 17" }
}

icon! { Link "lucide lucide-link"
        path { d: "M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71" }
        path { d: "M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71" }
}

icon! { ListChecks "lucide lucide-list-checks"
        path { d: "M13 5h8" }
        path { d: "M13 12h8" }
        path { d: "M13 19h8" }
        path { d: "m3 17 2 2 4-4" }
        path { d: "m3 7 2 2 4-4" }
}

icon! { ListFilter "lucide lucide-list-filter"
        path { d: "M2 5h20" }
        path { d: "M6 12h12" }
        path { d: "M9 19h6" }
}

icon! { Lock "lucide lucide-lock"
        rect { width: "18", height: "11", x: "3", y: "11", rx: "2", ry: "2" }
        path { d: "M7 11V7a5 5 0 0 1 10 0v4" }
}

icon! { MailWarning "lucide lucide-mail-exclamation-point lucide-mail-warning lucide-mail-alert"
        path { d: "M22 10.5V6a2 2 0 0 0-2-2H4a2 2 0 0 0-2 2v12c0 1.1.9 2 2 2h12.5" }
        path { d: "m22 7-8.97 5.7a1.94 1.94 0 0 1-2.06 0L2 7" }
        path { d: "M20 14v4" }
        path { d: "M20 22v.01" }
}

icon! { Map "lucide lucide-map"
        path { d: "M14.106 5.553a2 2 0 0 0 1.788 0l3.659-1.83A1 1 0 0 1 21 4.619v12.764a1 1 0 0 1-.553.894l-4.553 2.277a2 2 0 0 1-1.788 0l-4.212-2.106a2 2 0 0 0-1.788 0l-3.659 1.83A1 1 0 0 1 3 19.381V6.618a1 1 0 0 1 .553-.894l4.553-2.277a2 2 0 0 1 1.788 0z" }
        path { d: "M15 5.764v15" }
        path { d: "M9 3.236v15" }
}

icon! { MapPin "lucide lucide-map-pin"
        path { d: "M20 10c0 4.993-5.539 10.193-7.399 11.799a1 1 0 0 1-1.202 0C9.539 20.193 4 14.993 4 10a8 8 0 0 1 16 0" }
        circle { cx: "12", cy: "10", r: "3" }
}

icon! { Menu "lucide lucide-menu"
        path { d: "M4 5h16" }
        path { d: "M4 12h16" }
        path { d: "M4 19h16" }
}

icon! { MessageCircleQuestion "lucide lucide-message-circle-question-mark lucide-message-circle-question"
        path { d: "M2.992 16.342a2 2 0 0 1 .094 1.167l-1.065 3.29a1 1 0 0 0 1.236 1.168l3.413-.998a2 2 0 0 1 1.099.092 10 10 0 1 0-4.777-4.719" }
        path { d: "M9 9.5a3 2.5 0 016 0c0 2-2 2-3 3.5" }
        path { d: "M12 17h.01" }
}

icon! { MessageSquare "lucide lucide-message-square"
        path { d: "M22 17a2 2 0 0 1-2 2H6.828a2 2 0 0 0-1.414.586l-2.202 2.202A.71.71 0 0 1 2 21.286V5a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2z" }
}

icon! { MessagesSquare "lucide lucide-messages-square"
        path { d: "M16 10a2 2 0 0 1-2 2H6.828a2 2 0 0 0-1.414.586l-2.202 2.202A.71.71 0 0 1 2 14.286V4a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z" }
        path { d: "M20 9a2 2 0 0 1 2 2v10.286a.71.71 0 0 1-1.212.502l-2.202-2.202A2 2 0 0 0 17.172 19H10a2 2 0 0 1-2-2v-1" }
}

icon! { Mic "lucide lucide-mic"
        path { d: "M12 19v3" }
        path { d: "M19 10v2a7 7 0 0 1-14 0v-2" }
        rect { x: "9", y: "2", width: "6", height: "13", rx: "3" }
}

icon! { Minimize2 "lucide lucide-minimize-2"
        path { d: "m14 10 7-7" }
        path { d: "M20 10h-6V4" }
        path { d: "m3 21 7-7" }
        path { d: "M4 14h6v6" }
}

icon! { Minus "lucide lucide-minus"
        path { d: "M5 12h14" }
}

icon! { Monitor "lucide lucide-monitor"
        rect { width: "20", height: "14", x: "2", y: "3", rx: "2" }
        line { x1: "8", x2: "16", y1: "21", y2: "21" }
        line { x1: "12", x2: "12", y1: "17", y2: "21" }
}

icon! { Moon "lucide lucide-moon"
        path { d: "M20.985 12.486a9 9 0 1 1-9.473-9.472c.405-.022.617.46.402.803a6 6 0 0 0 8.268 8.268c.344-.215.825-.004.803.401" }
}

icon! { MousePointer2 "lucide lucide-mouse-pointer-2"
        path { d: "M4.037 4.688a.495.495 0 0 1 .651-.651l16 6.5a.5.5 0 0 1-.063.947l-6.124 1.58a2 2 0 0 0-1.438 1.435l-1.579 6.126a.5.5 0 0 1-.947.063z" }
}

icon! { Package "lucide lucide-package"
        path { d: "M11 21.73a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73z" }
        path { d: "M12 22V12" }
        polyline { points: "3.29 7 12 12 20.71 7" }
        path { d: "m7.5 4.27 9 5.15" }
}

icon! { Palette "lucide lucide-palette"
        path { d: "M12 22a1 1 0 0 1 0-20 10 9 0 0 1 10 9 5 5 0 0 1-5 5h-2.25a1.75 1.75 0 0 0-1.4 2.8l.3.4a1.75 1.75 0 0 1-1.4 2.8z" }
        circle { cx: "13.5", cy: "6.5", r: ".5", fill: "currentColor" }
        circle { cx: "17.5", cy: "10.5", r: ".5", fill: "currentColor" }
        circle { cx: "6.5", cy: "12.5", r: ".5", fill: "currentColor" }
        circle { cx: "8.5", cy: "7.5", r: ".5", fill: "currentColor" }
}

icon! { PanelLeft "lucide lucide-panel-left lucide-sidebar"
        rect { width: "18", height: "18", x: "3", y: "3", rx: "2" }
        path { d: "M9 3v18" }
}

icon! { PanelLeftClose "lucide lucide-panel-left-close lucide-sidebar-close"
        rect { width: "18", height: "18", x: "3", y: "3", rx: "2" }
        path { d: "M9 3v18" }
        path { d: "m16 15-3-3 3-3" }
}

icon! { PanelLeftOpen "lucide lucide-panel-left-open lucide-sidebar-open"
        rect { width: "18", height: "18", x: "3", y: "3", rx: "2" }
        path { d: "M9 3v18" }
        path { d: "m14 9 3 3-3 3" }
}

icon! { PanelRight "lucide lucide-panel-right"
        rect { width: "18", height: "18", x: "3", y: "3", rx: "2" }
        path { d: "M15 3v18" }
}

icon! { Paperclip "lucide lucide-paperclip"
        path { d: "m16 6-8.414 8.586a2 2 0 0 0 2.829 2.829l8.414-8.586a4 4 0 1 0-5.657-5.657l-8.379 8.551a6 6 0 1 0 8.485 8.485l8.379-8.551" }
}

icon! { Pause "lucide lucide-pause"
        rect { x: "14", y: "3", width: "5", height: "18", rx: "1" }
        rect { x: "5", y: "3", width: "5", height: "18", rx: "1" }
}

icon! { PenLine "lucide lucide-pen-line lucide-edit-3"
        path { d: "M13 21h8" }
        path { d: "M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z" }
}

icon! { Pencil "lucide lucide-pencil"
        path { d: "M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z" }
        path { d: "m15 5 4 4" }
}

icon! { PencilLine "lucide lucide-pencil-line"
        path { d: "M13 21h8" }
        path { d: "m15 5 4 4" }
        path { d: "M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z" }
}

icon! { Pin "lucide lucide-pin"
        path { d: "M12 17v5" }
        path { d: "M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z" }
}

icon! { PinOff "lucide lucide-pin-off"
        path { d: "M12 17v5" }
        path { d: "M15 9.34V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H7.89" }
        path { d: "m2 2 20 20" }
        path { d: "M9 9v1.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h11" }
}

icon! { Play "lucide lucide-play"
        path { d: "M5 5a2 2 0 0 1 3.008-1.728l11.997 6.998a2 2 0 0 1 .003 3.458l-12 7A2 2 0 0 1 5 19z" }
}

icon! { Plug "lucide lucide-plug"
        path { d: "M12 22v-5" }
        path { d: "M15 8V2" }
        path { d: "M17 8a1 1 0 0 1 1 1v4a4 4 0 0 1-4 4h-4a4 4 0 0 1-4-4V9a1 1 0 0 1 1-1z" }
        path { d: "M9 8V2" }
}

icon! { Plus "lucide lucide-plus"
        path { d: "M5 12h14" }
        path { d: "M12 5v14" }
}

icon! { PlusSquare "lucide lucide-square-plus lucide-plus-square"
        rect { width: "18", height: "18", x: "3", y: "3", rx: "2" }
        path { d: "M8 12h8" }
        path { d: "M12 8v8" }
}

icon! { Power "lucide lucide-power"
        path { d: "M12 2v10" }
        path { d: "M18.4 6.6a9 9 0 1 1-12.77.04" }
}

icon! { Puzzle "lucide lucide-puzzle"
        path { d: "M15.39 4.39a1 1 0 0 0 1.68-.474 2.5 2.5 0 1 1 3.014 3.015 1 1 0 0 0-.474 1.68l1.683 1.682a2.414 2.414 0 0 1 0 3.414L19.61 15.39a1 1 0 0 1-1.68-.474 2.5 2.5 0 1 0-3.014 3.015 1 1 0 0 1 .474 1.68l-1.683 1.682a2.414 2.414 0 0 1-3.414 0L8.61 19.61a1 1 0 0 0-1.68.474 2.5 2.5 0 1 1-3.014-3.015 1 1 0 0 0 .474-1.68l-1.683-1.682a2.414 2.414 0 0 1 0-3.414L4.39 8.61a1 1 0 0 1 1.68.474 2.5 2.5 0 1 0 3.014-3.015 1 1 0 0 1-.474-1.68l1.683-1.682a2.414 2.414 0 0 1 3.414 0z" }
}

icon! { Quote "lucide lucide-quote"
        path { d: "M16 3a2 2 0 0 0-2 2v6a2 2 0 0 0 2 2 1 1 0 0 1 1 1v1a2 2 0 0 1-2 2 1 1 0 0 0-1 1v2a1 1 0 0 0 1 1 6 6 0 0 0 6-6V5a2 2 0 0 0-2-2z" }
        path { d: "M5 3a2 2 0 0 0-2 2v6a2 2 0 0 0 2 2 1 1 0 0 1 1 1v1a2 2 0 0 1-2 2 1 1 0 0 0-1 1v2a1 1 0 0 0 1 1 6 6 0 0 0 6-6V5a2 2 0 0 0-2-2z" }
}

icon! { RefreshCw "lucide lucide-refresh-cw"
        path { d: "M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8" }
        path { d: "M21 3v5h-5" }
        path { d: "M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16" }
        path { d: "M8 16H3v5" }
}

icon! { Repeat "lucide lucide-repeat"
        path { d: "m17 2 4 4-4 4" }
        path { d: "M3 11v-1a4 4 0 0 1 4-4h14" }
        path { d: "m7 22-4-4 4-4" }
        path { d: "M21 13v1a4 4 0 0 1-4 4H3" }
}

icon! { RotateCcw "lucide lucide-rotate-ccw"
        path { d: "M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8" }
        path { d: "M3 3v5h5" }
}

icon! { RotateCw "lucide lucide-rotate-cw"
        path { d: "M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8" }
        path { d: "M21 3v5h-5" }
}

icon! { Scan "lucide lucide-scan"
        path { d: "M3 7V5a2 2 0 0 1 2-2h2" }
        path { d: "M17 3h2a2 2 0 0 1 2 2v2" }
        path { d: "M21 17v2a2 2 0 0 1-2 2h-2" }
        path { d: "M7 21H5a2 2 0 0 1-2-2v-2" }
}

icon! { ScrollText "lucide lucide-scroll-text"
        path { d: "M15 12h-5" }
        path { d: "M15 8h-5" }
        path { d: "M19 17V5a2 2 0 0 0-2-2H4" }
        path { d: "M8 21h12a2 2 0 0 0 2-2v-1a1 1 0 0 0-1-1H11a1 1 0 0 0-1 1v1a2 2 0 1 1-4 0V5a2 2 0 1 0-4 0v2a1 1 0 0 0 1 1h3" }
}

icon! { Search "lucide lucide-search"
        path { d: "m21 21-4.34-4.34" }
        circle { cx: "11", cy: "11", r: "8" }
}

icon! { Send "lucide lucide-send"
        path { d: "M14.536 21.686a.5.5 0 0 0 .937-.024l6.5-19a.496.496 0 0 0-.635-.635l-19 6.5a.5.5 0 0 0-.024.937l7.93 3.18a2 2 0 0 1 1.112 1.11z" }
        path { d: "m21.854 2.147-10.94 10.939" }
}

icon! { Settings "lucide lucide-settings"
        path { d: "M9.671 4.136a2.34 2.34 0 0 1 4.659 0 2.34 2.34 0 0 0 3.319 1.915 2.34 2.34 0 0 1 2.33 4.033 2.34 2.34 0 0 0 0 3.831 2.34 2.34 0 0 1-2.33 4.033 2.34 2.34 0 0 0-3.319 1.915 2.34 2.34 0 0 1-4.659 0 2.34 2.34 0 0 0-3.32-1.915 2.34 2.34 0 0 1-2.33-4.033 2.34 2.34 0 0 0 0-3.831A2.34 2.34 0 0 1 6.35 6.051a2.34 2.34 0 0 0 3.319-1.915" }
        circle { cx: "12", cy: "12", r: "3" }
}

icon! { Settings2 "lucide lucide-settings-2"
        path { d: "M14 17H5" }
        path { d: "M19 7h-9" }
        circle { cx: "17", cy: "17", r: "3" }
        circle { cx: "7", cy: "7", r: "3" }
}

icon! { ShieldCheck "lucide lucide-shield-check"
        path { d: "M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z" }
        path { d: "m9 12 2 2 4-4" }
}

icon! { ShieldOff "lucide lucide-shield-off"
        path { d: "m2 2 20 20" }
        path { d: "M5 5a1 1 0 0 0-1 1v7c0 5 3.5 7.5 7.67 8.94a1 1 0 0 0 .67.01c2.35-.82 4.48-1.97 5.9-3.71" }
        path { d: "M9.309 3.652A12.252 12.252 0 0 0 11.24 2.28a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1v7a9.784 9.784 0 0 1-.08 1.264" }
}

icon! { Slash "lucide lucide-slash"
        path { d: "M22 2 2 22" }
}

icon! { Smartphone "lucide lucide-smartphone"
        rect { width: "14", height: "20", x: "5", y: "2", rx: "2", ry: "2" }
        path { d: "M12 18h.01" }
}

icon! { Sparkle "lucide lucide-sparkle"
        path { d: "M11.017 2.814a1 1 0 0 1 1.966 0l1.051 5.558a2 2 0 0 0 1.594 1.594l5.558 1.051a1 1 0 0 1 0 1.966l-5.558 1.051a2 2 0 0 0-1.594 1.594l-1.051 5.558a1 1 0 0 1-1.966 0l-1.051-5.558a2 2 0 0 0-1.594-1.594l-5.558-1.051a1 1 0 0 1 0-1.966l5.558-1.051a2 2 0 0 0 1.594-1.594z" }
}

icon! { Sparkles "lucide lucide-sparkles lucide-stars"
        path { d: "M11.017 2.814a1 1 0 0 1 1.966 0l1.051 5.558a2 2 0 0 0 1.594 1.594l5.558 1.051a1 1 0 0 1 0 1.966l-5.558 1.051a2 2 0 0 0-1.594 1.594l-1.051 5.558a1 1 0 0 1-1.966 0l-1.051-5.558a2 2 0 0 0-1.594-1.594l-5.558-1.051a1 1 0 0 1 0-1.966l5.558-1.051a2 2 0 0 0 1.594-1.594z" }
        path { d: "M20 2v4" }
        path { d: "M22 4h-4" }
        circle { cx: "4", cy: "20", r: "2" }
}

icon! { Square "lucide lucide-square"
        rect { width: "18", height: "18", x: "3", y: "3", rx: "2" }
}

icon! { SquareKanban "lucide lucide-square-kanban lucide-kanban-square"
        rect { width: "18", height: "18", x: "3", y: "3", rx: "2" }
        path { d: "M8 7v7" }
        path { d: "M12 7v4" }
        path { d: "M16 7v9" }
}

icon! { SquarePen "lucide lucide-square-pen lucide-pen-box lucide-edit lucide-pen-square"
        path { d: "M12 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7" }
        path { d: "M18.375 2.625a1 1 0 0 1 3 3l-9.013 9.014a2 2 0 0 1-.853.505l-2.873.84a.5.5 0 0 1-.62-.62l.84-2.873a2 2 0 0 1 .506-.852z" }
}

icon! { SquareTerminal "lucide lucide-square-terminal lucide-terminal-square"
        path { d: "m7 11 2-2-2-2" }
        path { d: "M11 13h4" }
        rect { width: "18", height: "18", x: "3", y: "3", rx: "2", ry: "2" }
}

icon! { Sun "lucide lucide-sun"
        circle { cx: "12", cy: "12", r: "4" }
        path { d: "M12 2v2" }
        path { d: "M12 20v2" }
        path { d: "m4.93 4.93 1.41 1.41" }
        path { d: "m17.66 17.66 1.41 1.41" }
        path { d: "M2 12h2" }
        path { d: "M20 12h2" }
        path { d: "m6.34 17.66-1.41 1.41" }
        path { d: "m19.07 4.93-1.41 1.41" }
}

icon! { Tag "lucide lucide-tag"
        path { d: "M12.586 2.586A2 2 0 0 0 11.172 2H4a2 2 0 0 0-2 2v7.172a2 2 0 0 0 .586 1.414l8.704 8.704a2.426 2.426 0 0 0 3.42 0l6.58-6.58a2.426 2.426 0 0 0 0-3.42z" }
        circle { cx: "7.5", cy: "7.5", r: ".5", fill: "currentColor" }
}

icon! { Terminal "lucide lucide-terminal"
        path { d: "M12 19h8" }
        path { d: "m4 17 6-6-6-6" }
}

icon! { TextSearch "lucide lucide-text-search"
        path { d: "M21 5H3" }
        path { d: "M10 12H3" }
        path { d: "M10 19H3" }
        circle { cx: "17", cy: "15", r: "3" }
        path { d: "m21 19-1.9-1.9" }
}

icon! { Ticket "lucide lucide-ticket"
        path { d: "M2 9a3 3 0 0 1 0 6v2a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-2a3 3 0 0 1 0-6V7a2 2 0 0 0-2-2H4a2 2 0 0 0-2 2Z" }
        path { d: "M13 5v2" }
        path { d: "M13 17v2" }
        path { d: "M13 11v2" }
}

icon! { Timer "lucide lucide-timer"
        line { x1: "10", x2: "14", y1: "2", y2: "2" }
        line { x1: "12", x2: "15", y1: "14", y2: "11" }
        circle { cx: "12", cy: "14", r: "8" }
}

icon! { Trash2 "lucide lucide-trash lucide-trash-2"
        path { d: "M10 11v6" }
        path { d: "M14 11v6" }
        path { d: "M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6" }
        path { d: "M3 6h18" }
        path { d: "M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2" }
}

icon! { Undo2 "lucide lucide-undo-2"
        path { d: "M9 14 4 9l5-5" }
        path { d: "M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5a5.5 5.5 0 0 1-5.5 5.5H11" }
}

icon! { UploadCloud "lucide lucide-cloud-upload lucide-upload-cloud"
        path { d: "M12 13v8" }
        path { d: "M4 14.899A7 7 0 1 1 15.71 8h1.79a4.5 4.5 0 0 1 2.5 8.242" }
        path { d: "m8 17 4-4 4 4" }
}

icon! { User "lucide lucide-user"
        path { d: "M19 21v-2a4 4 0 0 0-4-4H9a4 4 0 0 0-4 4v2" }
        circle { cx: "12", cy: "7", r: "4" }
}

icon! { UserMinus "lucide lucide-user-minus"
        path { d: "M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2" }
        circle { cx: "9", cy: "7", r: "4" }
        line { x1: "22", x2: "16", y1: "11", y2: "11" }
}

icon! { UserPlus "lucide lucide-user-plus"
        path { d: "M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2" }
        circle { cx: "9", cy: "7", r: "4" }
        line { x1: "19", x2: "19", y1: "8", y2: "14" }
        line { x1: "22", x2: "16", y1: "11", y2: "11" }
}

icon! { UserRound "lucide lucide-user-round lucide-user-2"
        circle { cx: "12", cy: "8", r: "5" }
        path { d: "M20 21a8 8 0 0 0-16 0" }
}

icon! { Users "lucide lucide-users"
        path { d: "M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2" }
        path { d: "M16 3.128a4 4 0 0 1 0 7.744" }
        path { d: "M22 21v-2a4 4 0 0 0-3-3.87" }
        circle { cx: "9", cy: "7", r: "4" }
}

icon! { Video "lucide lucide-video"
        path { d: "m16 13 5.223 3.482a.5.5 0 0 0 .777-.416V7.87a.5.5 0 0 0-.752-.432L16 10.5" }
        rect { x: "2", y: "6", width: "14", height: "12", rx: "2" }
}

icon! { Volume1 "lucide lucide-volume-1"
        path { d: "M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.4 1.4 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.4 1.4 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z" }
        path { d: "M16 9a5 5 0 0 1 0 6" }
}

icon! { Volume2 "lucide lucide-volume-2"
        path { d: "M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.4 1.4 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.4 1.4 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z" }
        path { d: "M16 9a5 5 0 0 1 0 6" }
        path { d: "M19.364 18.364a9 9 0 0 0 0-12.728" }
}

icon! { WandSparkles "lucide lucide-wand-sparkles lucide-wand-2"
        path { d: "m21.64 3.64-1.28-1.28a1.21 1.21 0 0 0-1.72 0L2.36 18.64a1.21 1.21 0 0 0 0 1.72l1.28 1.28a1.2 1.2 0 0 0 1.72 0L21.64 5.36a1.2 1.2 0 0 0 0-1.72" }
        path { d: "m14 7 3 3" }
        path { d: "M5 6v4" }
        path { d: "M19 14v4" }
        path { d: "M10 2v2" }
        path { d: "M7 8H3" }
        path { d: "M21 16h-4" }
        path { d: "M11 3H9" }
}

icon! { Waypoints "lucide lucide-waypoints"
        path { d: "m10.586 5.414-5.172 5.172" }
        path { d: "m18.586 13.414-5.172 5.172" }
        path { d: "M6 12h12" }
        circle { cx: "12", cy: "20", r: "2" }
        circle { cx: "12", cy: "4", r: "2" }
        circle { cx: "20", cy: "12", r: "2" }
        circle { cx: "4", cy: "12", r: "2" }
}

icon! { Wrench "lucide lucide-wrench"
        path { d: "M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.106-3.105c.32-.322.863-.22.983.218a6 6 0 0 1-8.259 7.057l-7.91 7.91a1 1 0 0 1-2.999-3l7.91-7.91a6 6 0 0 1 7.057-8.259c.438.12.54.662.219.984z" }
}

icon! { X "lucide lucide-x"
        path { d: "M18 6 6 18" }
        path { d: "m6 6 12 12" }
}

pub use AlertCircle as CircleAlert;
pub use Image as ImageIcon;
pub use Ellipsis as MoreHorizontal;
pub use PlusSquare as SquarePlus;
pub use AlertTriangle as TriangleAlert;
