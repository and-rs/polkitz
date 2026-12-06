{
  craneLib,
  lib,
  stdenv,
  pkg-config,
  makeWrapper,
  gettext,
  libxkbcommon,
  wayland,
  vulkan-loader,
  libGL,
  xorg,
  polkit,
  libiconv,
  makeFontsConf,
  dejavu_fonts,
  ...
}: let
  inherit (lib.fileset) toSource difference gitTracked unions fileFilter;
in
  craneLib.buildPackage {
    src = toSource {
      root = ./.;
      fileset =
        difference (gitTracked ./.)
        (unions [
          (fileFilter (file: file.hasExt "nix") ./.)
        ]);
    };
    strictDeps = true;

    nativeBuildInputs = [
      pkg-config
      makeWrapper
      gettext
    ];

    buildInputs =
      [
      ]
      ++ lib.optionals stdenv.isDarwin [
        libiconv
      ];

    #  Takes advantage of nixpkgs manually editing PACKAGE_PREFIX by grabbing it from
    #  the binary itself.
    #  https://github.com/NixOS/nixpkgs/blob/9b5328b7f761a7bbdc0e332ac4cf076a3eedb89b/pkgs/development/libraries/polkit/default.nix#L142
    #  https://github.com/polkit-org/polkit/blob/d89c3604e2a86f4904566896c89e1e6b037a6f50/src/polkitagent/polkitagentsession.c#L599
    preBuild = ''
      export POLKIT_AGENT_HELPER_PATH="$(strings ${polkit.out}/lib/libpolkit-agent-1.so | grep "polkit-agent-helper-1")"
      export POLKITZ_DEFAULT_LOCALE_DIR="$out/share/locale"
    '';

    preCheck = ''
      export FONTCONFIG_FILE=${makeFontsConf {fontDirectories = [dejavu_fonts];}}
    '';

    postInstall = ''
      install -Dm644 LICENSE "$out/share/licenses/polkitz/LICENSE"
      for catalog in po/*.po; do
        locale="$(basename "$catalog" .po)"
        mkdir -p "$out/share/locale/$locale/LC_MESSAGES"
        msgfmt "$catalog" -o "$out/share/locale/$locale/LC_MESSAGES/polkitz.mo"
      done
      wrapProgram "$out/bin/polkitz" \
        --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath [
        libxkbcommon
        wayland
        vulkan-loader
        libGL
        xorg.libX11
        xorg.libXcursor
        xorg.libXi
        xorg.libXrandr
      ]}
    '';

    meta = {
      description = "Polkit authentication agent written with Iced";
      homepage = "https://github.com/and-rs/polkitz";
      license = lib.licenses.asl20;
      mainProgram = "polkitz";
      maintainers = with lib.maintainers; [NotAShelf];
      inherit (polkit.meta) platforms;
    };
  }
