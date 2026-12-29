# Packs what build-rpm.sh has built; the program is not compiled here.
Name:           slipcard
Version:        %{package_version}
Release:        1%{?dist}
Summary:        Anki vocabulary cards in a timed popup
License:        Apache-2.0
URL:            https://github.com/petroladkin/slipcard
ExclusiveArch:  x86_64
%global debug_package %{nil}

%description
A tray icon, and every few minutes an Anki card in the middle of the screen,
on top of everything and without taking the keyboard. Answer it there or let
it close. The schedule and the sync stay in Anki, reached through AnkiConnect.

%install
install -Dm755 %{stage}/slipcard %{buildroot}%{_bindir}/slipcard
install -Dm644 %{stage}/slipcard.desktop %{buildroot}%{_datadir}/applications/io.github.petroladkin.Slipcard.desktop
install -Dm644 -t %{buildroot}%{_licensedir}/slipcard %{stage}/LICENSE %{stage}/NOTICE %{stage}/THIRD-PARTY

%files
%{_bindir}/slipcard
%{_datadir}/applications/io.github.petroladkin.Slipcard.desktop
%license %{_licensedir}/slipcard
