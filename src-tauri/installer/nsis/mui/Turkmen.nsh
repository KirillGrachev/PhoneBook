;Language: Turkmen (1090)
;By Joost Verburg

!insertmacro LANGFILE "Turkmen" = "Türkmençe" =

!ifdef MUI_WELCOMEPAGE
  ${LangFileString} MUI_TEXT_WELCOME_INFO_TITLE "$(^NameDA) gurnamasyna hoş geldiniz"
  ${LangFileString} MUI_TEXT_WELCOME_INFO_TEXT "Gurnaş $(^NameDA) gurnamasyny tamamlamaga size ýol-ýol görkezýär.$\r$\n$\r$\nGurnaşy başlatmazdan öň beýleki ähli programmalary ýapmak maslahat berilýär. Şeýlelikde kompyýuteriňizi täzeden goşmanyz gerek bolmazdan degişli ulgam faýllaryny täzelemek mümkin bolar.$\r$\n$\r$\n$_CLICK"
!endif

!ifdef MUI_UNWELCOMEPAGE
  ${LangFileString} MUI_UNTEXT_WELCOME_INFO_TITLE "$(^NameDA) Godyryjyna Hoş Geldiňiz"
  ${LangFileString} MUI_UNTEXT_WELCOME_INFO_TEXT "$(^NameDA)-y göçürip aýyrmak boýunça size kömek ederis.$\r$\n$\r$\nGöçürip aýyrmak başlanmazdan ozal, $(^NameDA)-yň işlenmeýändigine göz ýetiriň.$\r$\n$\r$\n$_CLICK"
!endif

!ifdef MUI_LICENSEPAGE
  ${LangFileString} MUI_TEXT_LICENSE_TITLE "Lisenziýa ylalaşygy"
  ${LangFileString} MUI_TEXT_LICENSE_SUBTITLE "$(^NameDA) gurmakdan öň lisenziýa şertlerini gözden geçiriň."
  ${LangFileString} MUI_INNERTEXT_LICENSE_BOTTOM "Şertnamanyň şertlerini kabul edýän bolsaňyz, dowam etmek üçin Kabul edýärin düwmesine basyň. $(^NameDA) gurmak üçin şertnamany kabul etmeli."
  ${LangFileString} MUI_INNERTEXT_LICENSE_BOTTOM_CHECKBOX "Şertnamanyň şertlerini kabul edýän bolsaňyz, aşakdaky barlag gutjygyny belläň. $(^NameDA) gurmak üçin şertnamany kabul etmeli. $_CLICK"
  ${LangFileString} MUI_INNERTEXT_LICENSE_BOTTOM_RADIOBUTTONS "Şertnamanyň şertlerini kabul edýän bolsaňyz, aşakdaky birinji warianty saýlaň. $(^NameDA) gurmak üçin şertnamany kabul etmeli. $_CLICK"
!endif

!ifdef MUI_UNLICENSEPAGE
  ${LangFileString} MUI_UNTEXT_LICENSE_TITLE "Lisensiýa ylalaşygy"
  ${LangFileString} MUI_UNTEXT_LICENSE_SUBTITLE "$(^NameDA) gurnyşyny aýyrmazdan öň lisenziýa şertlerini gözden geçiriň."
  ${LangFileString} MUI_UNINNERTEXT_LICENSE_BOTTOM "Şertnamanyň şertlerini kabul etseňiz, dowam etmek üçin Men Kabul Edýärin düwmesine basyň. $(^NameDA) düzümleými aýyrmak üçin şertnamany kabul etmeli."
  ${LangFileString} MUI_UNINNERTEXT_LICENSE_BOTTOM_CHECKBOX "Şertnamanyň şertlerini kabul edýän bolsaňyz, aşakdaky barlag gutjygyny basyň. $(^NameDA) programmasyny aýyrmak üçin şertnamany kabul etmeliňiz. $_CLICK"
  ${LangFileString} MUI_UNINNERTEXT_LICENSE_BOTTOM_RADIOBUTTONS "Şertnamanyň şertlerini kabul edýän bolsaňyz, aşakdaky birinji warianty saýlaň. $(^NameDA) programmasyny aýyrmak üçin şertnamany kabul etmeliňiz. $_CLICK"
!endif

!ifdef MUI_LICENSEPAGE | MUI_UNLICENSEPAGE
  ${LangFileString} MUI_INNERTEXT_LICENSE_TOP "Şertnamanyň galan bölegini görmek üçin Page Down düwmesini basyň"
!endif

!ifdef MUI_COMPONENTSPAGE
  ${LangFileString} MUI_TEXT_COMPONENTS_TITLE "Komponentleri Saýlaň"
  ${LangFileString} MUI_TEXT_COMPONENTS_SUBTITLE "$(^NameDA)-nyň haýsy aýratynlyklaryny gurmak isleýärsiňiz."
!endif

!ifdef MUI_UNCOMPONENTSPAGE
  ${LangFileString} MUI_UNTEXT_COMPONENTS_TITLE "Komponentleri Saýlaň"
  ${LangFileString} MUI_UNTEXT_COMPONENTS_SUBTITLE "Aýrmak isleýän $(^NameDA) aýratynlyklaryňyzy saýlaň"
!endif

!ifdef MUI_COMPONENTSPAGE | MUI_UNCOMPONENTSPAGE
  ${LangFileString} MUI_INNERTEXT_COMPONENTS_DESCRIPTION_TITLE "Beýany"
  !ifndef NSIS_CONFIG_COMPONENTPAGE_ALTERNATIVE
    ${LangFileString} MUI_INNERTEXT_COMPONENTS_DESCRIPTION_INFO "Komponentiň düşündirişini görmek üçin syçanyňyzy onuň üstünde saklaň."
  !else
    ${LangFileString} MUI_INNERTEXT_COMPONENTS_DESCRIPTION_INFO "Düşündirişini görmek üçin bir komponent saýlaň."
  !endif
!endif

!ifdef MUI_DIRECTORYPAGE
  ${LangFileString} MUI_TEXT_DIRECTORY_TITLE "Gurnama ýerini saýlaň"
  ${LangFileString} MUI_TEXT_DIRECTORY_SUBTITLE "$(^NameDA) gurnamak üçin papkany saýlaň."
!endif

!ifdef MUI_UNDIRECTORYPAGE
  ${LangFileString} MUI_UNTEXT_DIRECTORY_TITLE "Gurnamadan aýyrmak ýerini saýlaň"
  ${LangFileString} MUI_UNTEXT_DIRECTORY_SUBTITLE "$(^NameDA)-y aýyrmak üçin bukžany saýlaň."
!endif

!ifdef MUI_INSTFILESPAGE
  ${LangFileString} MUI_TEXT_INSTALLING_TITLE "Ornaýarys"
  ${LangFileString} MUI_TEXT_INSTALLING_SUBTITLE "$(^NameDA) gurnalýarka, haýallykly garaşyň."
  ${LangFileString} MUI_TEXT_FINISH_TITLE "Gurnama tamamlandy"
  ${LangFileString} MUI_TEXT_FINISH_SUBTITLE "Gurnama üstünlikli tamamlandy."
  ${LangFileString} MUI_TEXT_ABORT_TITLE "Gurnama ýatyryldy"
  ${LangFileString} MUI_TEXT_ABORT_SUBTITLE "Gurnama üstünlikli tamamlanmady."
!endif

!ifdef MUI_UNINSTFILESPAGE
  ${LangFileString} MUI_UNTEXT_UNINSTALLING_TITLE "Aýrylýar"
  ${LangFileString} MUI_UNTEXT_UNINSTALLING_SUBTITLE "$(^NameDA) aýrylýarka, garaşyň."
  ${LangFileString} MUI_UNTEXT_FINISH_TITLE "Godyş tamamlendi"
  ${LangFileString} MUI_UNTEXT_FINISH_SUBTITLE "Godyş üstünlikli tamamlandy."
  ${LangFileString} MUI_UNTEXT_ABORT_TITLE "Gýkdirme ýatyryldy"
  ${LangFileString} MUI_UNTEXT_ABORT_SUBTITLE "Godyrmak üstünlikli tamamlanmady."
!endif

!ifdef MUI_FINISHPAGE
  ${LangFileString} MUI_TEXT_FINISH_INFO_TITLE "$(^NameDA) gurnamasyny tamamlamak"
  ${LangFileString} MUI_TEXT_FINISH_INFO_TEXT "$(^NameDA) kompýuteriňize gurduldy.$\r$\n$\r$\nGurdujyny ýapmak üçin Tamamlany basyň."
  ${LangFileString} MUI_TEXT_FINISH_INFO_REBOOT "$(^NameDA) gurnamasyny tamamlamak üçin kompyuteriňizi täzeden goýmeli. Häzir täzeden goýmak isleýärsiňizmi?"
!endif

!ifdef MUI_UNFINISHPAGE
  ${LangFileString} MUI_UNTEXT_FINISH_INFO_TITLE "$(^NameDA) Göçürmesi Tamamlanýar"
  ${LangFileString} MUI_UNTEXT_FINISH_INFO_TEXT "$(^NameDA) kompyýuteriňizden aýryldy.$\r$\n$\r$\nGurnamany ýapmak üçin Tamamlamaga basyň."
  ${LangFileString} MUI_UNTEXT_FINISH_INFO_REBOOT "$(^NameDA) gazylyp aýrylmagyny tamamlamak üçin kompyýuteriňizi täzeden goýbermeli. Häzir täzeden goýbersiňizmi?"
!endif

!ifdef MUI_FINISHPAGE | MUI_UNFINISHPAGE
  ${LangFileString} MUI_TEXT_FINISH_REBOOTNOW "Häzir täzeden başlat"
  ${LangFileString} MUI_TEXT_FINISH_REBOOTLATER "Soňra özüm täzeden başlatmak isleýärin"
  ${LangFileString} MUI_TEXT_FINISH_RUN "&Başlat $(^NameDA)"
  ${LangFileString} MUI_TEXT_FINISH_SHOWREADME "&Readme görkez"
  ${LangFileString} MUI_BUTTONTEXT_FINISH "&Tamamlamak"
!endif

!ifdef MUI_STARTMENUPAGE
  ${LangFileString} MUI_TEXT_STARTMENU_TITLE "Başlangyç menýusynyň gaturyny saýlaň"
  ${LangFileString} MUI_TEXT_STARTMENU_SUBTITLE "$(^NameDA) gysga ýollary üçin Baş Menýu gatlakyny saýlaň."
  ${LangFileString} MUI_INNERTEXT_STARTMENU_TOP "Programmanyň gysga ýollaryny döretmek isleýän Start Menýu folderini saýlaň. Täze folder döretmek üçin adyny hem ýazyp bilersiňiz."
  ${LangFileString} MUI_INNERTEXT_STARTMENU_CHECKBOX "Gysga ýollar döretme"
!endif

!ifdef MUI_UNCONFIRMPAGE
  ${LangFileString} MUI_UNTEXT_CONFIRM_TITLE "$(^NameDA) göçürmek"
  ${LangFileString} MUI_UNTEXT_CONFIRM_SUBTITLE "$(^NameDA) kompýuteriňizden aýyryň."
!endif

!ifdef MUI_ABORTWARNING
  ${LangFileString} MUI_TEXT_ABORTWARNING "$(^Name) gurnamasynyňdan çykmak isleýändigiňize anyk ynanýarsyňyzmy?"
!endif

!ifdef MUI_UNABORTWARNING
  ${LangFileString} MUI_UNTEXT_ABORTWARNING "$(^Name) Gazylyşyndan çykmak isleýändigiňize ynanýarsyňyzmy?"
!endif

!ifdef MULTIUSER_INSTALLMODEPAGE
  ${LangFileString} MULTIUSER_TEXT_INSTALLMODE_TITLE "Ulanyjylary saýlaň"
  ${LangFileString} MULTIUSER_TEXT_INSTALLMODE_SUBTITLE "$(^NameDA) haýsy ulanyjylar üçin gurnamak isleýändigiňizi saýlaň."
  ${LangFileString} MULTIUSER_INNERTEXT_INSTALLMODE_TOP "$(^NameDA) diňe özüňiz üçin ýa-da bu kompyuteriň ähli ulanyjylary üçin goýmak isleýändigiňizi saýlaň. $(^ClickNext)"
  ${LangFileString} MULTIUSER_INNERTEXT_INSTALLMODE_ALLUSERS "Bu kompýuteri ulanýan islendik adam üçin gurnaň"
  ${LangFileString} MULTIUSER_INNERTEXT_INSTALLMODE_CURRENTUSER "Diňe özüme gur"
!endif

!if 0
  ${LangFileString} LANGDLL_WINDOWTITLE "Gurnaýjynyň dili"
  ${LangFileString} LANGDLL_INFO "Iltimas, dil saýlaň."
!endif
