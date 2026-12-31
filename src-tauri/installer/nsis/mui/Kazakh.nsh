;Language: Kazakh (1087)
;By Joost Verburg

!insertmacro LANGFILE "Kazakh" = "Қазақша" =

!ifdef MUI_WELCOMEPAGE
  ${LangFileString} MUI_TEXT_WELCOME_INFO_TITLE "$(^NameDA) орнатушысына қош келдіңіз"
  ${LangFileString} MUI_TEXT_WELCOME_INFO_TEXT "Орнату сізді $(^NameDA) орнату барысында қадам-қадаммен басшылықтайды.$\r$\n$\r$\nОрнатуды бастамас бұрын барлық басқа қосымшаларды жапқан дұрыс. Бұл компьютерді қайта қоспай жүйе файлдарын жаңартуға мүмкіндік береді.$\r$\n$\r$\n$_CLICK"
!endif

!ifdef MUI_UNWELCOMEPAGE
  ${LangFileString} MUI_UNTEXT_WELCOME_INFO_TITLE "$(^NameDA) орнуды жоюға қош келдіңіз"
  ${LangFileString} MUI_UNTEXT_WELCOME_INFO_TEXT "Орнату бағдарламасы $(^NameDA) өнімін жою барысында сізді қадам сайын бағыттайды.$\r$\n$\r$\nЖоюды бастамас бұрын $(^NameDA) қосымшасының жұмыс істемейтініне көз жеткізіңіз.$\r$\n$\r$\n$_CLICK"
!endif

!ifdef MUI_LICENSEPAGE
  ${LangFileString} MUI_TEXT_LICENSE_TITLE "Лицензиялық келісім"
  ${LangFileString} MUI_TEXT_LICENSE_SUBTITLE "$(^NameDA) орнату алдында лицензия шарттарын қарап шығыңыз"
  ${LangFileString} MUI_INNERTEXT_LICENSE_BOTTOM "Келісімшарт шарттарын қабылдасаңыз, жалғастыру үшін Келісемін батырмасын басыңыз. $(^NameDA) орнату үшін келісімшартты қабылдауыңыз керек"
  ${LangFileString} MUI_INNERTEXT_LICENSE_BOTTOM_CHECKBOX "Келісімшарт шарттарын қабылдасаңыз, төмендегі белгілеу өрісін басыңыз. $(^NameDA) орнату үшін келісімшартты қабылдауыңыз керек. $_CLICK"
  ${LangFileString} MUI_INNERTEXT_LICENSE_BOTTOM_RADIOBUTTONS "Келісімшарт шарттарын қабылдасаңыз, төмендегі бірінші нұсқаны таңдаңыз. $(^NameDA) орнату үшін келісімшартты қабылдау керек. $_CLICK"
!endif

!ifdef MUI_UNLICENSEPAGE
  ${LangFileString} MUI_UNTEXT_LICENSE_TITLE "Лицензиялық келісім"
  ${LangFileString} MUI_UNTEXT_LICENSE_SUBTITLE "Орнатуны жоюдан бұрын $(^NameDA) лицензия шарттарын қарап шығыңыз."
  ${LangFileString} MUI_UNINNERTEXT_LICENSE_BOTTOM "Келісімшарттың шарттарын қабылдасаңыз, жалғастыру үшін Келісемін батырмасын басыңыз. $(^NameDA) өшіру үшін келісімшартты қабылдауыңыз керек."
  ${LangFileString} MUI_UNINNERTEXT_LICENSE_BOTTOM_CHECKBOX "Келісімшарттың шарттарын қабылдасаңыз, төмендегі тексеру қорапшасын басыңыз. $(^NameDA) өшіру үшін келісімшартты қабылдауыңыз керек. $_CLICK"
  ${LangFileString} MUI_UNINNERTEXT_LICENSE_BOTTOM_RADIOBUTTONS "Келісімшарттың шарттарын қабылдасаңыз, төмендегі бірінші нұсқаны таңдаңыз. $(^NameDA) өшіру үшін келісімшартты қабылдауыңыз керек. $_CLICK"
!endif

!ifdef MUI_LICENSEPAGE | MUI_UNLICENSEPAGE
  ${LangFileString} MUI_INNERTEXT_LICENSE_TOP "Келісімшарттың қалған бөлігін көру үшін Page Down пернесін басыңыз"
!endif

!ifdef MUI_COMPONENTSPAGE
  ${LangFileString} MUI_TEXT_COMPONENTS_TITLE "Компоненттерді таңдаңыз"
  ${LangFileString} MUI_TEXT_COMPONENTS_SUBTITLE "$(^NameDA) қандай компоненттерін орнату керек екеніңізді таңдаңыз."
!endif

!ifdef MUI_UNCOMPONENTSPAGE
  ${LangFileString} MUI_UNTEXT_COMPONENTS_TITLE "Компоненттерді таңдаңыз"
  ${LangFileString} MUI_UNTEXT_COMPONENTS_SUBTITLE "$(^NameDA) өнімінің қандай функцияларын өшіргіңіз келеді таңдаңыз."
!endif

!ifdef MUI_COMPONENTSPAGE | MUI_UNCOMPONENTSPAGE
  ${LangFileString} MUI_INNERTEXT_COMPONENTS_DESCRIPTION_TITLE "Сипаттама"
  !ifndef NSIS_CONFIG_COMPONENTPAGE_ALTERNATIVE
    ${LangFileString} MUI_INNERTEXT_COMPONENTS_DESCRIPTION_INFO "Компоненттің сипаттамасын көру үшін тышқанның курсорын оның үстіне орнатыңыз"
  !else
    ${LangFileString} MUI_INNERTEXT_COMPONENTS_DESCRIPTION_INFO "Сипаттамасын көру үшін компонентті таңдаңыз"
  !endif
!endif

!ifdef MUI_DIRECTORYPAGE
  ${LangFileString} MUI_TEXT_DIRECTORY_TITLE "Орнату орнын таңдаңыз"
  ${LangFileString} MUI_TEXT_DIRECTORY_SUBTITLE "$(^NameDA) орнатылатын қалтаны таңдаңыз."
!endif

!ifdef MUI_UNDIRECTORYPAGE
  ${LangFileString} MUI_UNTEXT_DIRECTORY_TITLE "Өшіру орналасу орнын таңдаңыз"
  ${LangFileString} MUI_UNTEXT_DIRECTORY_SUBTITLE "$(^NameDA) өшірілетін папканы таңдаңыз."
!endif

!ifdef MUI_INSTFILESPAGE
  ${LangFileString} MUI_TEXT_INSTALLING_TITLE "Орнату"
  ${LangFileString} MUI_TEXT_INSTALLING_SUBTITLE "$(^NameDA) орнатылуда, күте тұрыңыз"
  ${LangFileString} MUI_TEXT_FINISH_TITLE "Орнату аяқталды"
  ${LangFileString} MUI_TEXT_FINISH_SUBTITLE "Орнату сәтті аяқталды."
  ${LangFileString} MUI_TEXT_ABORT_TITLE "Орнату тоқтатылды"
  ${LangFileString} MUI_TEXT_ABORT_SUBTITLE "Орнату сәтті аяқталмады."
!endif

!ifdef MUI_UNINSTFILESPAGE
  ${LangFileString} MUI_UNTEXT_UNINSTALLING_TITLE "Өшірілуде"
  ${LangFileString} MUI_UNTEXT_UNINSTALLING_SUBTITLE "$(^NameDA) жойылып жатқандықтан, күте тұрыңыз."
  ${LangFileString} MUI_UNTEXT_FINISH_TITLE "Орнуды жою аяқталды"
  ${LangFileString} MUI_UNTEXT_FINISH_SUBTITLE "Орнуды жою сәтті аяқталды."
  ${LangFileString} MUI_UNTEXT_ABORT_TITLE "Орнатуны жою тоқтатылды"
  ${LangFileString} MUI_UNTEXT_ABORT_SUBTITLE "Өшіру сәтті аяқталмады."
!endif

!ifdef MUI_FINISHPAGE
  ${LangFileString} MUI_TEXT_FINISH_INFO_TITLE "$(^NameDA) орнатуы аяқталуда"
  ${LangFileString} MUI_TEXT_FINISH_INFO_TEXT "$(^NameDA) компьютеріңізге орнатылды.$\r$\n$\r$\nОрнатушыны жабу үшін Аяқтау батырмасын басыңыз."
  ${LangFileString} MUI_TEXT_FINISH_INFO_REBOOT "$(^NameDA) орнатуын аяқтау үшін компьютеріңізді қайта қосу қажет. Қазір қайта қосқыңыз келе ме?"
!endif

!ifdef MUI_UNFINISHPAGE
  ${LangFileString} MUI_UNTEXT_FINISH_INFO_TITLE "$(^NameDA) орнуды жою аяқталды"
  ${LangFileString} MUI_UNTEXT_FINISH_INFO_TEXT "$(^NameDA) компьютеріңізден жойылды.$\r$\n$\r$\nOrнатуны жабу үшін Аяқтау түймесін басыңыз."
  ${LangFileString} MUI_UNTEXT_FINISH_INFO_REBOOT "$(^NameDA) өшіруді аяқтау үшін компьютерді қайта қосу қажет. Компьютерді қазір қайта қоса бересіз бе?"
!endif

!ifdef MUI_FINISHPAGE | MUI_UNFINISHPAGE
  ${LangFileString} MUI_TEXT_FINISH_REBOOTNOW "Қазір қайта қосу"
  ${LangFileString} MUI_TEXT_FINISH_REBOOTLATER "Кейінірек қолмен қайта қосқыым келеді"
  ${LangFileString} MUI_TEXT_FINISH_RUN "&Іске қосу $(^NameDA)"
  ${LangFileString} MUI_TEXT_FINISH_SHOWREADME "&Түсініхатты көрсету"
  ${LangFileString} MUI_BUTTONTEXT_FINISH "&Аяқтау"
!endif

!ifdef MUI_STARTMENUPAGE
  ${LangFileString} MUI_TEXT_STARTMENU_TITLE "Бастау мәзірінің қалтасын таңдаңыз"
  ${LangFileString} MUI_TEXT_STARTMENU_SUBTITLE "$(^NameDA) әтістелмаларының Басты мәзір қалтасын таңдаңыз."
  ${LangFileString} MUI_INNERTEXT_STARTMENU_TOP "Бағдарламаның қысқа жолдарын жасағыңыз келетін басты мәзір қалтасын таңдаңыз. Жаңа қалта жасау үшін атау енгізуге де болады."
  ${LangFileString} MUI_INNERTEXT_STARTMENU_CHECKBOX "Жарлықтарды жасамау"
!endif

!ifdef MUI_UNCONFIRMPAGE
  ${LangFileString} MUI_UNTEXT_CONFIRM_TITLE "$(^NameDA) өшіру"
  ${LangFileString} MUI_UNTEXT_CONFIRM_SUBTITLE "Компьютеріңізден $(^NameDA) өшірілсін."
!endif

!ifdef MUI_ABORTWARNING
  ${LangFileString} MUI_TEXT_ABORTWARNING "Расimente $(^Name) орнатушысынан шыққыңыз келе ме?"
!endif

!ifdef MUI_UNABORTWARNING
  ${LangFileString} MUI_UNTEXT_ABORTWARNING "$(^Name) Орнатуны жоюдан шығуға сенімдісіз бе?"
!endif

!ifdef MULTIUSER_INSTALLMODEPAGE
  ${LangFileString} MULTIUSER_TEXT_INSTALLMODE_TITLE "Пайдаланушыларды таңдаңыз"
  ${LangFileString} MULTIUSER_TEXT_INSTALLMODE_SUBTITLE "$(^NameDA) қандай пайдаланушылар үшін орнату керектігін таңдаңыз."
  ${LangFileString} MULTIUSER_INNERTEXT_INSTALLMODE_TOP "$(^NameDA) бағдарламасын тек өзіңізге немесе осы компьютердегі барлық пайдаланушыларға орнату керек пе екенін таңдаңыз. $(^ClickNext)"
  ${LangFileString} MULTIUSER_INNERTEXT_INSTALLMODE_ALLUSERS "Осы компьютерді пайдаланатын барлық адам үшін орнату"
  ${LangFileString} MULTIUSER_INNERTEXT_INSTALLMODE_CURRENTUSER "Тек өзіме орнату"
!endif

!if 0
  ${LangFileString} LANGDLL_WINDOWTITLE "Орнату тілі"
  ${LangFileString} LANGDLL_INFO "Тілді таңдаңыз."
!endif
