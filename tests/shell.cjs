// A plain browser window for the tests. Electron is only a Chromium here that a script can drive.
const { app, BrowserWindow, clipboard } = require('electron');
app.commandLine.appendSwitch('autoplay-policy', 'no-user-gesture-required');
app.whenReady().then(() => { const w = new BrowserWindow({ width: 1320, height: 840, useContentSize: true, webPreferences: { preload: require('node:path').join(__dirname, 'preload.cjs'), sandbox: false } }); w.setMenu(null); void w.loadFile(process.env.EGG_PAGE); global.clipboard = clipboard; });
app.on('window-all-closed', () => app.quit());
