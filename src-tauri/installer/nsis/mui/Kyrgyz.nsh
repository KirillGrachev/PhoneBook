;Language: Kyrgyz (1088)
;By Joost Verburg

!insertmacro LANGFILE "Kyrgyz" = "Кыргызча" =

!ifdef MUI_WELCOMEPAGE
  ${LangFileString} MUI_TEXT_WELCOME_INFO_TITLE "$(^NameDA) орнотуусуна кош келиңиз"
  ${LangFileString} MUI_TEXT_WELCOME_INFO_TEXT "Орнотуу сизди $(^NameDA) орнотуу боюнча жетектейт.$\r$\n$\r$\nОрнотууну баштоодон мурун бардык башка программаларды жабуу сунушталат. Бул компьютерди кайра жүктөбөй тиешелүү системалык файлдарды жаңыртууга мүмкүнчүлүк берет.$\r$\n$\r$\n$_CLICK"
!endif

!ifdef MUI_UNWELCOMEPAGE
  ${LangFileString} MUI_UNTEXT_WELCOME_INFO_TITLE "$(^NameDA) тазалоосуна кош келиңиз"
  ${LangFileString} MUI_UNTEXT_WELCOME_INFO_TEXT "$(^NameDA) программасын өчүрүү боюнча орнотуучу сизди жетектейт.$\r$\n$\r$\nӨчүрүүнү баштоодон мурун $(^NameDA) иштебей турганын текшериңиз.$\r$\n$\r$\n$_CLICK"
!endif

!ifdef MUI_LICENSEPAGE
  ${LangFileString} MUI_TEXT_LICENSE_TITLE "Лицензия келишими"
  ${LangFileString} MUI_TEXT_LICENSE_SUBTITLE "$(^NameDA) орнотуудан мурун лицензия шарттарын карап чыгыңыз"
  ${LangFileString} MUI_INNERTEXT_LICENSE_BOTTOM "Келишимдин шарттарын кабыл алсаңыз, уландуруу үчүн I Agree баскычын басыңыз. $(^NameDA) орнотуу үчүн сиз келишимди кабыл алышыңыз керек."
  ${LangFileString} MUI_INNERTEXT_LICENSE_BOTTOM_CHECKBOX "Келишимдин шарттарын кабыл алсаңыз, төмөндөгү белги кутучасын басыңыз. $(^NameDA) орнотуу үчүн келишимди кабыл алуу керек. $_CLICK"
  ${LangFileString} MUI_INNERTEXT_LICENSE_BOTTOM_RADIOBUTTONS "Келишимдин шарттарын кабыл алсаңыз, төмөндөгү биринчи вариантты тандаңыз. $(^NameDA) орнотуу үчүн келишимди кабыл алуу керек. $_CLICK"
!endif

!ifdef MUI_UNLICENSEPAGE
  ${LangFileString} MUI_UNTEXT_LICENSE_TITLE "Лицензия келишими"
  ${LangFileString} MUI_UNTEXT_LICENSE_SUBTITLE "$(^NameDA) өчүрүүдөн мурун таратуу шарттарын карап чыгууңузду өтүнөбүз."
  ${LangFileString} MUI_UNINNERTEXT_LICENSE_BOTTOM "Келишимдин шарттарын кабыл алсаңыз, уландыруу үчүн Мен макулмун баскычын басыңыз. $(^NameDA) өчүрүү үчүн келишимди кабыл алуу керек."
  ${LangFileString} MUI_UNINNERTEXT_LICENSE_BOTTOM_CHECKBOX "Келишимдин шарттарын кабыл алсаңыз, төмөндөгү текшерүү кутучасын белгилеңиз. $(^NameDA) тазуу үчүн келишимди кабыл алуу керек. $_CLICK"
  ${LangFileString} MUI_UNINNERTEXT_LICENSE_BOTTOM_RADIOBUTTONS "Келишимдин шарттарын кабыл алсаңыз, төмөндөгү биринчи вариантты тандаңыз. $(^NameDA) өчүрүү үчүн келишимди кабыл алуу керек. $_CLICK"
!endif

!ifdef MUI_LICENSEPAGE | MUI_UNLICENSEPAGE
  ${LangFileString} MUI_INNERTEXT_LICENSE_TOP "Келишимдин калган бөлүгүн көрүү үчүн Page Down баскычын басыңыз"
!endif

!ifdef MUI_COMPONENTSPAGE
  ${LangFileString} MUI_TEXT_COMPONENTS_TITLE "Компоненттерди тандоо"
  ${LangFileString} MUI_TEXT_COMPONENTS_SUBTITLE "$(^NameDA)дын кайсы функцияларын орноткуңуз келет."
!endif

!ifdef MUI_UNCOMPONENTSPAGE
  ${LangFileString} MUI_UNTEXT_COMPONENTS_TITLE "Компоненттерди тандоо"
  ${LangFileString} MUI_UNTEXT_COMPONENTS_SUBTITLE "$(^NameDA) нын кайсы функцияларын өчүргүңүз келерин тандаңыз."
!endif

!ifdef MUI_COMPONENTSPAGE | MUI_UNCOMPONENTSPAGE
  ${LangFileString} MUI_INNERTEXT_COMPONENTS_DESCRIPTION_TITLE "Сүрөттөмө"
  !ifndef NSIS_CONFIG_COMPONENTPAGE_ALTERNATIVE
    ${LangFileString} MUI_INNERTEXT_COMPONENTS_DESCRIPTION_INFO "Сүрөттөмөнү көрүү үчүн чычканды компоненттин үстүнө алып барыңыз"
  !else
    ${LangFileString} MUI_INNERTEXT_COMPONENTS_DESCRIPTION_INFO "Сүрөттөмөсүн көрүү үчүн компонентти тандаңыз"
  !endif
!endif

!ifdef MUI_DIRECTORYPAGE
  ${LangFileString} MUI_TEXT_DIRECTORY_TITLE "Орнотуу ордун тандаңыз"
  ${LangFileString} MUI_TEXT_DIRECTORY_SUBTITLE "$(^NameDA) орнотулуучу папканы тандаңыз."
!endif

!ifdef MUI_UNDIRECTORYPAGE
  ${LangFileString} MUI_UNTEXT_DIRECTORY_TITLE "Орнотууну өчүрүү ордун тандаңыз"
  ${LangFileString} MUI_UNTEXT_DIRECTORY_SUBTITLE "$(^NameDA) орноштуруусун өчүрүү үчүн папканы тандаңыз."
!endif

!ifdef MUI_INSTFILESPAGE
  ${LangFileString} MUI_TEXT_INSTALLING_TITLE "Орнотуу"
  ${LangFileString} MUI_TEXT_INSTALLING_SUBTITLE "$(^NameDA) орнотулуп жатат, күтүп туруңуз"
  ${LangFileString} MUI_TEXT_FINISH_TITLE "Орнотуу аяктады"
  ${LangFileString} MUI_TEXT_FINISH_SUBTITLE "Орнотуу ийгиликтүү аяктады."
  ${LangFileString} MUI_TEXT_ABORT_TITLE "Орнотуу токтотулду"
  ${LangFileString} MUI_TEXT_ABORT_SUBTITLE "Орнотуу ийгиликтүү аяктаган жок."
!endif

!ifdef MUI_UNINSTFILESPAGE
  ${LangFileString} MUI_UNTEXT_UNINSTALLING_TITLE "Өчүрүлүүдө"
  ${LangFileString} MUI_UNTEXT_UNINSTALLING_SUBTITLE "$(^NameDA) өчүрүлүп жатканда, күтүп туруңуз"
  ${LangFileString} MUI_UNTEXT_FINISH_TITLE "Татып алуу аяктады"
  ${LangFileString} MUI_UNTEXT_FINISH_SUBTITLE "Өчүрүү ийгиликтүү аяктады."
  ${LangFileString} MUI_UNTEXT_ABORT_TITLE "Тегерме токтотулду"
  ${LangFileString} MUI_UNTEXT_ABORT_SUBTITLE "Деинсталляция ийгиликтүү аяктаган жок."
!endif

!ifdef MUI_FINISHPAGE
  ${LangFileString} MUI_TEXT_FINISH_INFO_TITLE "$(^NameDA) орнотуусун аяктоо"
  ${LangFileString} MUI_TEXT_FINISH_INFO_TEXT "$(^NameDA) компьютериңизге орнотулду.$\r$\n$\r$\nОрнотууну жабуу үчүн Аяктоо баскычын басыңыз."
  ${LangFileString} MUI_TEXT_FINISH_INFO_REBOOT "$(^NameDA) орнотуусун аяктоо үчүн компьютериңизди кайрадан жүктөшүңүз керек. Азыр кайрадан жүктөйсүзбү?"
!endif

!ifdef MUI_UNFINISHPAGE
  ${LangFileString} MUI_UNTEXT_FINISH_INFO_TITLE "$(^NameDA) өчүрүү аякталды"
  ${LangFileString} MUI_UNTEXT_FINISH_INFO_TEXT "$(^NameDA) компьютериңизден өчүрүлдү.$\r$\n$\r$\nОрнотууну жабуу үчүн Бүтүрүү баскычын басыңыз."
  ${LangFileString} MUI_UNTEXT_FINISH_INFO_REBOOT "$(^NameDA) орнотуусун жок кылууну аяктоо үчүн компьютерди кайрадан киргизүү керек. Азыр кайрадан киргизебисизби?"
!endif

!ifdef MUI_FINISHPAGE | MUI_UNFINISHPAGE
  ${LangFileString} MUI_TEXT_FINISH_REBOOTNOW "Азыр кайра жүктөө"
  ${LangFileString} MUI_TEXT_FINISH_REBOOTLATER "Кийин өзүм кол менен кайра жүктөймүн"
  ${LangFileString} MUI_TEXT_FINISH_RUN "&Аткаруу $(^NameDA)"
  ${LangFileString} MUI_TEXT_FINISH_SHOWREADME "&Readme көрсөтүү"
  ${LangFileString} MUI_BUTTONTEXT_FINISH "&Аяктоо"
!endif

!ifdef MUI_STARTMENUPAGE
  ${LangFileString} MUI_TEXT_STARTMENU_TITLE "Баштоо менюсунун папкасын тандаңыз"
  ${LangFileString} MUI_TEXT_STARTMENU_SUBTITLE "$(^NameDA) шорткаттары үчүн Баштоо менюсунун тескемесин тандаңыз."
  ${LangFileString} MUI_INNERTEXT_STARTMENU_TOP "Программанын шилтемелерин түзгүңүз келген башталыш меню тизмесин тандаңыз. Ошондой эле жаңы тизме түзүү үчүн ат жазсаңыз болот"
  ${LangFileString} MUI_INNERTEXT_STARTMENU_CHECKBOX "Тез жолдорду түзбөө"
!endif

!ifdef MUI_UNCONFIRMPAGE
  ${LangFileString} MUI_UNTEXT_CONFIRM_TITLE "$(^NameDA) орнотуусун өчүрүү"
  ${LangFileString} MUI_UNTEXT_CONFIRM_SUBTITLE "$(^NameDA) компьютериңизден өчүрүлсүн."
!endif

!ifdef MUI_ABORTWARNING
  ${LangFileString} MUI_TEXT_ABORTWARNING "$(^Name) орнотуусунан чыгууну чын эле каалайсызбы?"
!endif

!ifdef MUI_UNABORTWARNING
  ${LangFileString} MUI_UNTEXT_ABORTWARNING "$(^Name) орнотууну өчүрүү токтотулсынбы?"
!endif

!ifdef MULTIUSER_INSTALLMODEPAGE
  ${LangFileString} MULTIUSER_TEXT_INSTALLMODE_TITLE "Колдонуучуларды тандоо"
  ${LangFileString} MULTIUSER_TEXT_INSTALLMODE_SUBTITLE "Кайсы колдонуучулар үчүн $(^NameDA) орнотулаарын тандаңыз."
  ${LangFileString} MULTIUSER_INNERTEXT_INSTALLMODE_TOP "$(^NameDA) программасын өзүңүз гана үчүн же бул компьютердин бардык колдонуучулары үчүн орнотуу керектигин тандаңыз $(^ClickNext)"
  ${LangFileString} MULTIUSER_INNERTEXT_INSTALLMODE_ALLUSERS "Бул компьютерди колдонгон бардык адамдар үчүн орнотуу"
  ${LangFileString} MULTIUSER_INNERTEXT_INSTALLMODE_CURRENTUSER "Мен үчүн гана орнотуу"
!endif

!if 0
  ${LangFileString} LANGDLL_WINDOWTITLE "Орнотуучу тили"
  ${LangFileString} LANGDLL_INFO "Тил тандаңыз"
!endif
