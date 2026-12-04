const fs = require("fs");
const path = require("path");
const { withAndroidManifest, withDangerousMod } = require("@expo/config-plugins");

const BACKGROUND = "#141414";
const ACCENT = "#2F6FED";

function patchResources(config) {
  return withDangerousMod(config, [
    "android",
    async (next) => {
      const res = path.join(next.modRequest.projectRoot, "android/app/src/main/res");
      const colorsPath = path.join(res, "values/colors.xml");
      if (fs.existsSync(colorsPath)) {
        let colors = fs.readFileSync(colorsPath, "utf8");
        colors = colors
          .replace(/#FFFFFF|#ffffff/g, BACKGROUND)
          .replace(/#023c69/g, ACCENT);
        fs.writeFileSync(colorsPath, colors);
      }
      const nightPath = path.join(res, "values-night/colors.xml");
      fs.mkdirSync(path.dirname(nightPath), { recursive: true });
      fs.writeFileSync(
        nightPath,
        `<resources>\n  <color name="splashscreen_background">${BACKGROUND}</color>\n</resources>\n`,
      );
      const stylesPath = path.join(res, "values/styles.xml");
      if (fs.existsSync(stylesPath)) {
        let styles = fs.readFileSync(stylesPath, "utf8");
        styles = styles
          .replace("Theme.AppCompat.Light.NoActionBar", "Theme.AppCompat.NoActionBar")
          .replace(/@android:color\/black/g, "#ffffff");
        if (!styles.includes("android:navigationBarColor")) {
          styles = styles.replace(
            "</style>",
            `  <item name="android:navigationBarColor">${BACKGROUND}</item>\n    <item name="android:windowBackground">${BACKGROUND}</item>\n    <item name="android:colorBackground">${BACKGROUND}</item>\n  </style>`,
          );
        }
        fs.writeFileSync(stylesPath, styles);
      }
      return next;
    },
  ]);
}

function withCleartext(config) {
  return withAndroidManifest(config, (next) => {
    const application = next.modResults.manifest.application?.[0];
    if (application) {
      application.$["android:usesCleartextTraffic"] = "true";
    }
    return next;
  });
}

module.exports = (config) => patchResources(withCleartext(config));
