;Language: Maltese (1082)
;By Joost Verburg

!insertmacro LANGFILE "Maltese" = "Malti" =

!ifdef MUI_WELCOMEPAGE
  ${LangFileString} MUI_TEXT_WELCOME_INFO_TITLE "Merħba fil-Setup ta' $(^NameDA)"
  ${LangFileString} MUI_TEXT_WELCOME_INFO_TEXT "L-Setup se jgħinek pass pass fl-istallazzjoni ta' $(^NameDA).$\r$\n$\r$\nHuwa rakkomandat li tagħlaq l-applikazzjonijiet kollha l-oħra qabel ma tibda l-Setup. Dan se jippermetti li jiġu aġġornati l-fajls tas-sistema rilevanti mingħajr ma tkun meħtieġa tibda mill-ġdid il-kompjuter tiegħek.$\r$\n$\r$\n$_CLICK"
!endif

!ifdef MUI_UNWELCOMEPAGE
  ${LangFileString} MUI_UNTEXT_WELCOME_INFO_TITLE "Merħba fl-Neħħi tal-$(^NameDA)"
  ${LangFileString} MUI_UNTEXT_WELCOME_INFO_TEXT "L-Setup se jgħinek pass pass mat-tneħħija ta' $(^NameDA).$\r$\n$\r$\nQabel tibda t-tneħħija, kun żgur li $(^NameDA) mhuwiex qed jaħdem.$\r$\n$\r$\n$_CLICK"
!endif

!ifdef MUI_LICENSEPAGE
  ${LangFileString} MUI_TEXT_LICENSE_TITLE "Ftehim tal-Liċenzja"
  ${LangFileString} MUI_TEXT_LICENSE_SUBTITLE "Jekk jogħġbok irrevedi t-termini tal-liċenzja qabel ma t'installa $(^NameDA)."
  ${LangFileString} MUI_INNERTEXT_LICENSE_BOTTOM "Jekk taċċetta l-kundizzjonijiet tal-ftehim, agħfas Jaħbam biex tkompli. Trid taċċetta l-ftehim biex tinnistall $(^NameDA)."
  ${LangFileString} MUI_INNERTEXT_LICENSE_BOTTOM_CHECKBOX "Jekk taċċetta t-termini tal-ftehim, ikklikkja l-kaxxa ta' ċekkjar hawn taħt. Trid taċċetta l-ftehim biex tinnistall $(^NameDA). $_CLICK"
  ${LangFileString} MUI_INNERTEXT_LICENSE_BOTTOM_RADIOBUTTONS "Jekk taċċetta t-termini tal-ftehim, agżel l-ewwel għażla hawn taħt. Trid taċċetta l-ftehim biex t'installa $(^NameDA). $_CLICK"
!endif

!ifdef MUI_UNLICENSEPAGE
  ${LangFileString} MUI_UNTEXT_LICENSE_TITLE "Ftehim tal-Liċenzja"
  ${LangFileString} MUI_UNTEXT_LICENSE_SUBTITLE "Jekk jogħġbok irrevedi t-termini tal-liċenzja qabel ma tneħħi l-$(^NameDA)."
  ${LangFileString} MUI_UNINNERTEXT_LICENSE_BOTTOM "Jekk taċċetta l-kundizzjonijiet tal-ftehim, ikklikkja Naċċetta biex tkompli. Trid taċċetta l-ftehim biex tneħħi l-$(^NameDA)."
  ${LangFileString} MUI_UNINNERTEXT_LICENSE_BOTTOM_CHECKBOX "Jekk taċċetta l-kundizzjonijiet tal-ftehim, agħfas fuq il-kaxxa ta' ċekkjarġġ hawn taħt. Trid taċċetta l-ftehim biex tneħħi l-$(^NameDA). $_CLICK"
  ${LangFileString} MUI_UNINNERTEXT_LICENSE_BOTTOM_RADIOBUTTONS "Jekk taċċetta t-termini tal-ftehim, agżel l-ewwel għażla ta' hawn taħt. Trid taċċetta l-ftehim biex tneħħi l-$(^NameDA). $_CLICK"
!endif

!ifdef MUI_LICENSEPAGE | MUI_UNLICENSEPAGE
  ${LangFileString} MUI_INNERTEXT_LICENSE_TOP "Agħfas Page Down biex tara l-bqija tal-ftehim."
!endif

!ifdef MUI_COMPONENTSPAGE
  ${LangFileString} MUI_TEXT_COMPONENTS_TITLE "Agħżel il-Komponenti"
  ${LangFileString} MUI_TEXT_COMPONENTS_SUBTITLE "Agħżel liema karatteristiċi ta' $(^NameDA) trid t'installa."
!endif

!ifdef MUI_UNCOMPONENTSPAGE
  ${LangFileString} MUI_UNTEXT_COMPONENTS_TITLE "Agħżel il-Komponenti"
  ${LangFileString} MUI_UNTEXT_COMPONENTS_SUBTITLE "Agħżel liema karatteristiċi ta' $(^NameDA) trid tneħħi."
!endif

!ifdef MUI_COMPONENTSPAGE | MUI_UNCOMPONENTSPAGE
  ${LangFileString} MUI_INNERTEXT_COMPONENTS_DESCRIPTION_TITLE "Deskrizzjoni"
  !ifndef NSIS_CONFIG_COMPONENTPAGE_ALTERNATIVE
    ${LangFileString} MUI_INNERTEXT_COMPONENTS_DESCRIPTION_INFO "Poġġi l-maws fuq komponent biex tara d-deskrizzjoni tiegħu."
  !else
    ${LangFileString} MUI_INNERTEXT_COMPONENTS_DESCRIPTION_INFO "Agħżel komponent biex tara d-deskrizzjoni tiegħu."
  !endif
!endif

!ifdef MUI_DIRECTORYPAGE
  ${LangFileString} MUI_TEXT_DIRECTORY_TITLE "Agħżel il-Post tal-Installazzjoni"
  ${LangFileString} MUI_TEXT_DIRECTORY_SUBTITLE "Agħżel il-faldra fejn t'installa $(^NameDA)."
!endif

!ifdef MUI_UNDIRECTORYPAGE
  ${LangFileString} MUI_UNTEXT_DIRECTORY_TITLE "Agħżel il-Post tal-Neħħa"
  ${LangFileString} MUI_UNTEXT_DIRECTORY_SUBTITLE "Agħżel il-fald minn fejn se jitneħħa $(^NameDA)."
!endif

!ifdef MUI_INSTFILESPAGE
  ${LangFileString} MUI_TEXT_INSTALLING_TITLE "Qed jitwaħħal"
  ${LangFileString} MUI_TEXT_INSTALLING_SUBTITLE "Stenna waqt li $(^NameDA) jiġi installat."
  ${LangFileString} MUI_TEXT_FINISH_TITLE "L-Installazzjoni Tlestiet"
  ${LangFileString} MUI_TEXT_FINISH_SUBTITLE "L-istallazzjoni tlestiet b'suċċess."
  ${LangFileString} MUI_TEXT_ABORT_TITLE "L-Installazzjoni ġiet interrotta"
  ${LangFileString} MUI_TEXT_ABORT_SUBTITLE "L-istallazzjoni ma tlestietx b'suċċess."
!endif

!ifdef MUI_UNINSTFILESPAGE
  ${LangFileString} MUI_UNTEXT_UNINSTALLING_TITLE "Qed jitneħħa"
  ${LangFileString} MUI_UNTEXT_UNINSTALLING_SUBTITLE "Stenna waqt li $(^NameDA) jitneħħa"
  ${LangFileString} MUI_UNTEXT_FINISH_TITLE "Diżinstallazzjoni Kleet"
  ${LangFileString} MUI_UNTEXT_FINISH_SUBTITLE "It-tneħħija kienet complew b'suċċess."
  ${LangFileString} MUI_UNTEXT_ABORT_TITLE "Id-diżinstallazzjoni ġiet interrotta"
  ${LangFileString} MUI_UNTEXT_ABORT_SUBTITLE "It-tneħħija ma tlestietx b'suċċess."
!endif

!ifdef MUI_FINISHPAGE
  ${LangFileString} MUI_TEXT_FINISH_INFO_TITLE "Tlestix tal-Setup ta' $(^NameDA)"
  ${LangFileString} MUI_TEXT_FINISH_INFO_TEXT "$(^NameDA) inċistaljat fuq il-kompjuter tiegħek.$\r$\n$\r$\nAgħfas Tmiem biex tagħlaq l-Setup."
  ${LangFileString} MUI_TEXT_FINISH_INFO_REBOOT "Il-kompjuter tiegħek irid jerġa' jibda mill-ġdid biex jitwettaq l-istallazzjoni ta' $(^NameDA). Trid tibda mill-ġdid issa?"
!endif

!ifdef MUI_UNFINISHPAGE
  ${LangFileString} MUI_UNTEXT_FINISH_INFO_TITLE "Tlestix tat-tneħħija ta' $(^NameDA)"
  ${LangFileString} MUI_UNTEXT_FINISH_INFO_TEXT "$(^NameDA) inħassar minn fuq il-kompjuter tiegħek.$\r$\n$\r$\nAgħfas Finish biex tagħlaq l-Setup."
  ${LangFileString} MUI_UNTEXT_FINISH_INFO_REBOOT "Il-kompjuter tiegħek irid jerġa' jitgħadda biex jitlest it-tneħħija ta' $(^NameDA). Trid tibda l-kompjuter mill-ġdid issa?"
!endif

!ifdef MUI_FINISHPAGE | MUI_UNFINISHPAGE
  ${LangFileString} MUI_TEXT_FINISH_REBOOTNOW "Agħmel reboot issa"
  ${LangFileString} MUI_TEXT_FINISH_REBOOTLATER "Nrid nirribojtjaw manualment aktar tard"
  ${LangFileString} MUI_TEXT_FINISH_RUN "&Wettaq $(^NameDA)"
  ${LangFileString} MUI_TEXT_FINISH_SHOWREADME "&Uri l-Readme"
  ${LangFileString} MUI_BUTTONTEXT_FINISH "&Tmiem"
!endif

!ifdef MUI_STARTMENUPAGE
  ${LangFileString} MUI_TEXT_STARTMENU_TITLE "Agħżel l-Folder tal-Menu tal-Bidu"
  ${LangFileString} MUI_TEXT_STARTMENU_SUBTITLE "Agħżel folder tal-Menu tal-Bidu għall-ħsijiet ta' $(^NameDA)."
  ${LangFileString} MUI_INNERTEXT_STARTMENU_TOP "Agżel il-folder tal-Menu tal-Bidu li fih trid toħloq l-aċċessuri qasira tal-programm. Tista' tdaħħal wkoll isem biex toħloq folder ġdid."
  ${LangFileString} MUI_INNERTEXT_STARTMENU_CHECKBOX "Ma toħloqx shortcuts"
!endif

!ifdef MUI_UNCONFIRMPAGE
  ${LangFileString} MUI_UNTEXT_CONFIRM_TITLE "Neħħi l-$(^NameDA)"
  ${LangFileString} MUI_UNTEXT_CONFIRM_SUBTITLE "Neħħi l-$(^NameDA) mill-kompjuter tiegħek."
!endif

!ifdef MUI_ABORTWARNING
  ${LangFileString} MUI_TEXT_ABORTWARNING "Inti ċert li trid tħalli l-Setup ta' $(^Name)?"
!endif

!ifdef MUI_UNABORTWARNING
  ${LangFileString} MUI_UNTEXT_ABORTWARNING "Inti żgur li trid titlaq mill-Imneħħija ta' $(^Name)?"
!endif

!ifdef MULTIUSER_INSTALLMODEPAGE
  ${LangFileString} MULTIUSER_TEXT_INSTALLMODE_TITLE "Agħżel l-Utenti"
  ${LangFileString} MULTIUSER_TEXT_INSTALLMODE_SUBTITLE "Agħżel għal liema utenti trid t'isost $(^NameDA)."
  ${LangFileString} MULTIUSER_INNERTEXT_INSTALLMODE_TOP "Agħżel jekk trid tinnistall $(^NameDA) biss għalik innifes jew għall-utenti kollha ta' dan il-kompjuter. $(^ClickNext)"
  ${LangFileString} MULTIUSER_INNERTEXT_INSTALLMODE_ALLUSERS "Installa għal kulħadd li juża dan il-kompjuter"
  ${LangFileString} MULTIUSER_INNERTEXT_INSTALLMODE_CURRENTUSER "Iinstalla għalija biss"
!endif

!if 0
  ${LangFileString} LANGDLL_WINDOWTITLE "Lingwa tal-Installatur"
  ${LangFileString} LANGDLL_INFO "Agħżel lingwa, jekk jogħġbok."
!endif
