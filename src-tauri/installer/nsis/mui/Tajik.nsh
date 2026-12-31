;Language: Tajik (1064)
;By Joost Verburg

!insertmacro LANGFILE "Tajik" = "Тоҷикӣ" =

!ifdef MUI_WELCOMEPAGE
  ${LangFileString} MUI_TEXT_WELCOME_INFO_TITLE "Хуш омадед ба насби $(^NameDA)"
  ${LangFileString} MUI_TEXT_WELCOME_INFO_TEXT "Насбкунӣ шуморо дар раванди насби $(^NameDA) роҳнамоӣ мекунад.$\r$\n$\r$\nТавсия дода мешавад, ки пеш аз оғози насбкунӣ ҳама барномаҳои дигарро пӯшед. Ин имкон медиҳад, ки файлҳои дахлдори система бидуни аз нав роҳандозӣ кардани компютер навсозӣ шаванд.$\r$\n$\r$\n$_CLICK"
!endif

!ifdef MUI_UNWELCOMEPAGE
  ${LangFileString} MUI_UNTEXT_WELCOME_INFO_TITLE "Хуш омадед ба нест кардани $(^NameDA)"
  ${LangFileString} MUI_UNTEXT_WELCOME_INFO_TEXT "Насбкунанда шуморо дар раванди нест кардани $(^NameDA) роҳнамоӣ мекунад.$\r$\n$\r$\nПеш аз оғози нест кардан боварӣ ҳосил кунед, ки $(^NameDA) кор намекунад.$\r$\n$\r$\n$_CLICK"
!endif

!ifdef MUI_LICENSEPAGE
  ${LangFileString} MUI_TEXT_LICENSE_TITLE "Созишномаи истифодабарӣ"
  ${LangFileString} MUI_TEXT_LICENSE_SUBTITLE "Лутфан, пеш аз насб кардани $(^NameDA) шартҳои иҷозатномаро баррасӣ кунед."
  ${LangFileString} MUI_INNERTEXT_LICENSE_BOTTOM "Агар шумо шартҳои созишро қабул кунед, барои идома додан тугмаи Ман розӣ ҳастам-ро пахш кунед. Барои насб кардани $(^NameDA) шумо бояд созишро қабул кунед."
  ${LangFileString} MUI_INNERTEXT_LICENSE_BOTTOM_CHECKBOX "Агар шумо шартҳои созишро қабул намоед, қуттии интихоби зеринро пахш кунед. Барои насб кардани $(^NameDA) шумо бояд созишро қабул намоед. $_CLICK"
  ${LangFileString} MUI_INNERTEXT_LICENSE_BOTTOM_RADIOBUTTONS "Агар шумо шартҳои созишро қабул кунед, варианти якуми зеринро интихоб намудед. Барои насб кардани $(^NameDA) шумо бояд созишро қабул кунед. $_CLICK"
!endif

!ifdef MUI_UNLICENSEPAGE
  ${LangFileString} MUI_UNTEXT_LICENSE_TITLE "Созишномаи иҷозатнома"
  ${LangFileString} MUI_UNTEXT_LICENSE_SUBTITLE "Лутфан пеш аз нест кардани $(^NameDA) шартҳои иҷозатномаро дида бароед."
  ${LangFileString} MUI_UNINNERTEXT_LICENSE_BOTTOM "Агар шумо шартҳои созишро қабул кунед, барои идома додани раванд «Ман розӣ ҳастам» -ро пахш кунед. Барои нест кардани $(^NameDA) шумо бояд созишро қабул кунед."
  ${LangFileString} MUI_UNINNERTEXT_LICENSE_BOTTOM_CHECKBOX "Агар шумо шартҳои созишро қабул намоед, қуттии интихоби дар поён ҷойгиршударо пахш кунед. Барои нест кардани $(^NameDA) шумо бояд созишро қабул намоед. $_CLICK"
  ${LangFileString} MUI_UNINNERTEXT_LICENSE_BOTTOM_RADIOBUTTONS "Агар шумо шартҳои созишро қабул намоед, варианти якуми зеринро интихоб кунед. Барои нест кардани $(^NameDA) шумо бояд созишро қабул кунед. $_CLICK"
!endif

!ifdef MUI_LICENSEPAGE | MUI_UNLICENSEPAGE
  ${LangFileString} MUI_INNERTEXT_LICENSE_TOP "Барои дидани қисми боқимондаи созишнома тугмаи Page Down-ро пахш кунед"
!endif

!ifdef MUI_COMPONENTSPAGE
  ${LangFileString} MUI_TEXT_COMPONENTS_TITLE "Интихоби ҷузъҳо"
  ${LangFileString} MUI_TEXT_COMPONENTS_SUBTITLE "Интихоб кунед, кадом хислатҳои $(^NameDA)-ро мехоҳед насб кунед"
!endif

!ifdef MUI_UNCOMPONENTSPAGE
  ${LangFileString} MUI_UNTEXT_COMPONENTS_TITLE "Интихоби ҷузъҳо"
  ${LangFileString} MUI_UNTEXT_COMPONENTS_SUBTITLE "Интихоб кунед, кадом хислатҳои $(^NameDA)ро мехоҳед нест кунед."
!endif

!ifdef MUI_COMPONENTSPAGE | MUI_UNCOMPONENTSPAGE
  ${LangFileString} MUI_INNERTEXT_COMPONENTS_DESCRIPTION_TITLE "Тавсиф"
  !ifndef NSIS_CONFIG_COMPONENTPAGE_ALTERNATIVE
    ${LangFileString} MUI_INNERTEXT_COMPONENTS_DESCRIPTION_INFO "Мушро боло ҷузъ баред, то тавсифи онро бинед."
  !else
    ${LangFileString} MUI_INNERTEXT_COMPONENTS_DESCRIPTION_INFO "Барои дидани тавзеҳи он ҷузъеро интихоб кунед."
  !endif
!endif

!ifdef MUI_DIRECTORYPAGE
  ${LangFileString} MUI_TEXT_DIRECTORY_TITLE "Интихоби макони насб"
  ${LangFileString} MUI_TEXT_DIRECTORY_SUBTITLE "Фолдереро интихоб кунед, ки $(^NameDA) дар он насб карда мешавад."
!endif

!ifdef MUI_UNDIRECTORYPAGE
  ${LangFileString} MUI_UNTEXT_DIRECTORY_TITLE "Интихоби ҷои несткунӣ"
  ${LangFileString} MUI_UNTEXT_DIRECTORY_SUBTITLE "Пуршарои, ки $(^NameDA) аз он нест карда мешавад, интихоб кунед."
!endif

!ifdef MUI_INSTFILESPAGE
  ${LangFileString} MUI_TEXT_INSTALLING_TITLE "Насб карда истодааст"
  ${LangFileString} MUI_TEXT_INSTALLING_SUBTITLE "Лутфан интизор шавед, то $(^NameDA) насб карда мешавад."
  ${LangFileString} MUI_TEXT_FINISH_TITLE "Насб анҷом ёфт"
  ${LangFileString} MUI_TEXT_FINISH_SUBTITLE "Насб бомуваффақият анҷом ёфт."
  ${LangFileString} MUI_TEXT_ABORT_TITLE "Насб қатъ гардид"
  ${LangFileString} MUI_TEXT_ABORT_SUBTITLE "Насб бо муваффақият ба анҷом нарасид."
!endif

!ifdef MUI_UNINSTFILESPAGE
  ${LangFileString} MUI_UNTEXT_UNINSTALLING_TITLE "Насб нест карда мешавад"
  ${LangFileString} MUI_UNTEXT_UNINSTALLING_SUBTITLE "Лутфан интизор шавед, то $(^NameDA) ҳазф карда мешавад"
  ${LangFileString} MUI_UNTEXT_FINISH_TITLE "Бекор кардани насб анҷом ёфт"
  ${LangFileString} MUI_UNTEXT_FINISH_SUBTITLE "Барҳам доштани барнома бомуваффақият анҷом ёфт"
  ${LangFileString} MUI_UNTEXT_ABORT_TITLE "Нест кардани насб бекор гардид"
  ${LangFileString} MUI_UNTEXT_ABORT_SUBTITLE "Барнома бо муваффақият аз навис бароварда нашуд."
!endif

!ifdef MUI_FINISHPAGE
  ${LangFileString} MUI_TEXT_FINISH_INFO_TITLE "Анҷоми насби $(^NameDA)"
  ${LangFileString} MUI_TEXT_FINISH_INFO_TEXT "$(^NameDA) дар компютери шумо насб карда шуд.$\r$\n$\r$\nБарои пӯшидани насбкунӣ «Finish»-ро пахш кунед."
  ${LangFileString} MUI_TEXT_FINISH_INFO_REBOOT "Барои ба итмом расонидани насби $(^NameDA) компютри шумо бояд аз нав роҳандозӣ карда шавад. Оё мехоҳед ҳозир аз нав роҳандозӣ кунед?"
!endif

!ifdef MUI_UNFINISHPAGE
  ${LangFileString} MUI_UNTEXT_FINISH_INFO_TITLE "Нестандалкунии $(^NameDA) ба анҷом расид"
  ${LangFileString} MUI_UNTEXT_FINISH_INFO_TEXT "$(^NameDA) аз компютери шумо ҳазф карда шуд.$\r$\n$\r$\nБарои пӯшидани Setup тугмаи Finish-ро пахш кунед."
  ${LangFileString} MUI_UNTEXT_FINISH_INFO_REBOOT "Барои иҷрои несткунии $(^NameDA) компютри шумо бояд аз нав роҳандозӣ карда шавад. Оё мехоҳед ҳозир аз нав роҳандозӣ кунед?"
!endif

!ifdef MUI_FINISHPAGE | MUI_UNFINISHPAGE
  ${LangFileString} MUI_TEXT_FINISH_REBOOTNOW "Ҳозир аз нав бонивозӣ кунед"
  ${LangFileString} MUI_TEXT_FINISH_REBOOTLATER "Мехоҳам баъдтар худам компютерро аз нав ба кор андозам"
  ${LangFileString} MUI_TEXT_FINISH_RUN "&Оғоз кардани $(^NameDA)"
  ${LangFileString} MUI_TEXT_FINISH_SHOWREADME "&Нишон додани Readme"
  ${LangFileString} MUI_BUTTONTEXT_FINISH "&Анҷом"
!endif

!ifdef MUI_STARTMENUPAGE
  ${LangFileString} MUI_TEXT_STARTMENU_TITLE "Интихоби папкии менюи оғоз"
  ${LangFileString} MUI_TEXT_STARTMENU_SUBTITLE "Барои кӯтоҳбарҳои $(^NameDA) папкии менюи оғозро интихоб кунед."
  ${LangFileString} MUI_INNERTEXT_STARTMENU_TOP "Бахши менюи Оғозро интихоб кунед, ки шумо мехоҳед миёнаравҳои барнома дар он эҷод шаванд. Шумо инчунин метавонед ном ворид кунед, то бахши нав эҷод шавад."
  ${LangFileString} MUI_INNERTEXT_STARTMENU_CHECKBOX "Яхтаҳо эҷод накунед"
!endif

!ifdef MUI_UNCONFIRMPAGE
  ${LangFileString} MUI_UNTEXT_CONFIRM_TITLE "Насбро аз байн бурдани $(^NameDA)"
  ${LangFileString} MUI_UNTEXT_CONFIRM_SUBTITLE "$(^NameDA)-ро аз компютери шумо нест кунед."
!endif

!ifdef MUI_ABORTWARNING
  ${LangFileString} MUI_TEXT_ABORTWARNING "Оё шумо мутмаин ҳастед, ки мехоҳед насби $(^Name)-ро қатъ кунед?"
!endif

!ifdef MUI_UNABORTWARNING
  ${LangFileString} MUI_UNTEXT_ABORTWARNING "Шумо мутмаин ҳастед, ки мехоҳед несткунии $(^Name)-ро қатъ кунед?"
!endif

!ifdef MULTIUSER_INSTALLMODEPAGE
  ${LangFileString} MULTIUSER_TEXT_INSTALLMODE_TITLE "Интихоби корбарон"
  ${LangFileString} MULTIUSER_TEXT_INSTALLMODE_SUBTITLE "Интихоб кунед, барои кадом корбарон мехоҳед $(^NameDA)-ро насб кунед."
  ${LangFileString} MULTIUSER_INNERTEXT_INSTALLMODE_TOP "Интихоб кунед, ки мехоҳед $(^NameDA)-ро танҳо барои худ насб кунед ё барои ҳамаи корбарони ин компютер. $(^ClickNext)"
  ${LangFileString} MULTIUSER_INNERTEXT_INSTALLMODE_ALLUSERS "Насб барои ҳар касе, ки ин компютерро истифода мебарад"
  ${LangFileString} MULTIUSER_INNERTEXT_INSTALLMODE_CURRENTUSER "Насб танҳо барои ман"
!endif

!if 0
  ${LangFileString} LANGDLL_WINDOWTITLE "Забони насбкунанда"
  ${LangFileString} LANGDLL_INFO "Лутфан забонро интихоб кунед."
!endif
