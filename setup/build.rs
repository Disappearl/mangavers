fn main() {
    static_vcruntime::metabuild();
    // Без этого манифеста Windows не даст современных окон с полосой прогресса и попросит права администратора.
    let mut r = tauri_winres::WindowsResource::new();
    r.set_icon("../shell/icons/icon.ico").set("ProductName", "Чистовик").set("FileDescription", "Установка «Чистовика»").set_manifest(
        r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
    <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
  </requestedPrivileges></security></trustInfo>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
  </windowsSettings></application>
</assembly>"#,
    );
    r.compile().expect("значок и манифест");
    println!("cargo:rerun-if-changed=build.rs");
}
