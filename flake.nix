{
  description = "Project Notes – OneNote-artige Notizapp mit freiem Canvas, Stift und PDF-Import";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAll = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAll (pkgs:
        let
          lib = pkgs.lib;
          # Bibliotheken, die winit/glutin/cpal erst zur Laufzeit per dlopen laden.
          runtimeLibs = with pkgs; [
            libGL
            vulkan-loader
            libxkbcommon
            wayland
            xorg.libX11
            xorg.libXcursor
            xorg.libXi
            xorg.libXrandr
            xorg.libxcb
            alsa-lib
          ];
        in
        rec {
          project-notes = pkgs.rustPlatform.buildRustPackage {
            pname = "project-notes";
            version = (lib.importTOML ./rust/Cargo.toml).workspace.package.version;

            src = lib.cleanSource ./.;
            cargoRoot = "rust";
            buildAndTestSubdir = "rust";
            cargoLock.lockFile = ./rust/Cargo.lock;
            cargoBuildFlags = [ "-p" "project-notes" ];
            cargoTestFlags = [ "-p" "project-notes" ];

            nativeBuildInputs = [ pkgs.pkg-config pkgs.makeWrapper pkgs.cmake ];
            buildInputs = [ pkgs.alsa-lib pkgs.libxkbcommon pkgs.wayland ];

            # nixpkgs setzt AWS_LC_SYS_USE_SYSTEM; aws-lc-sys (TLS im Updater) soll sich aber selbst bauen.
            preBuild = ''
              unset AWS_LC_SYS_USE_SYSTEM
            '';

            postInstall = ''
              wrapProgram $out/bin/project-notes \
                --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath runtimeLibs}

              install -Dm644 flatpak/ch.tim.projectnotes.desktop \
                $out/share/applications/ch.tim.projectnotes.desktop
              install -Dm644 build/icon-256.png \
                $out/share/icons/hicolor/256x256/apps/ch.tim.projectnotes.png
              install -Dm644 build/icon.svg \
                $out/share/icons/hicolor/scalable/apps/ch.tim.projectnotes.svg
              install -Dm644 build/linux/project-notes-mime.xml \
                $out/share/mime/packages/project-notes.xml
              install -Dm644 flatpak/ch.tim.projectnotes.metainfo.xml \
                $out/share/metainfo/ch.tim.projectnotes.metainfo.xml
            '';

            meta = {
              description = "OneNote-artige Notizapp mit freiem Canvas, Stift und PDF-Import";
              homepage = "https://github.com/SnowTimSwiss/Project-Notes";
              license = lib.licenses.gpl3Plus;
              mainProgram = "project-notes";
              platforms = systems;
            };
          };
          default = project-notes;
        });

      apps = forAll (pkgs: rec {
        project-notes = { type = "app"; program = "${self.packages.${pkgs.system}.project-notes}/bin/project-notes"; };
        default = project-notes;
      });

      devShells = forAll (pkgs: {
        default = pkgs.mkShell {
          inputsFrom = [ self.packages.${pkgs.system}.project-notes ];
          packages = [ pkgs.cargo pkgs.rustc pkgs.clippy pkgs.rustfmt ];
          LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (with pkgs; [
            libGL vulkan-loader libxkbcommon wayland xorg.libX11 xorg.libXcursor xorg.libXi xorg.libXrandr xorg.libxcb alsa-lib
          ]);
        };
      });
    };
}
