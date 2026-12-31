;Language: Azerbaijani (1068)
;By Joost Verburg

!insertmacro LANGFILE "Azerbaijani" = "Azərbaycan" =

!ifdef MUI_WELCOMEPAGE
  ${LangFileString} MUI_TEXT_WELCOME_INFO_TITLE "$(^NameDA) Quraşdırmasına xoş gəlmisiniz"
  ${LangFileString} MUI_TEXT_WELCOME_INFO_TEXT "Quraşdırma sizə $(^NameDA) proqramının quraşdırılması zamanı kömək edəcək.$\r$\n$\r$\nQuraşdırmaya başlamazdan əvvəl bütün digər proqramları bağlamaq tövsiyə olunur. Bu, kompüteri yenidən yükləmədən əlavə əlaqəli sistem faylını yeniləməyə imkan verəcəkdir.$\r$\n$\r$\n$_CLICK"
!endif

!ifdef MUI_UNWELCOMEPAGE
  ${LangFileString} MUI_UNTEXT_WELCOME_INFO_TITLE "$(^NameDA) Silməsinə xoş gəlmisiniz"
  ${LangFileString} MUI_UNTEXT_WELCOME_INFO_TEXT "Quraşdırıcı $(^NameDA) proqramının silinməsi zamanı sizə kömək edəcək.$\r$\n$\r$\nSilinməyə başlamazdan əvvəl $(^NameDA) proqramının işləmədiyə əmin olun.$\r$\n$\r$\n$_CLICK"
!endif

!ifdef MUI_LICENSEPAGE
  ${LangFileString} MUI_TEXT_LICENSE_TITLE "Lisenziya Razılaşması"
  ${LangFileString} MUI_TEXT_LICENSE_SUBTITLE "$(^NameDA) qurmağa başlamazdan əvvəl lisenziya şərtlərini oxuyun."
  ${LangFileString} MUI_INNERTEXT_LICENSE_BOTTOM "Sözləşmənin şərtlərini qəbul edirsinizsə, davam etmək üçün Razıyam klikləyin. $(^NameDA)-nı qurmaq üçün sözləşmənin şərtlərini qəbul etməlisiniz."
  ${LangFileString} MUI_INNERTEXT_LICENSE_BOTTOM_CHECKBOX "Müqavilənin şərtlərini qəbul edirsinizsə, aşağıdakı seçim qutusunu vurun. $(^NameDA) proqramını qurmaq üçün müqaviləni qəbul etməlisiniz. $_CLICK"
  ${LangFileString} MUI_INNERTEXT_LICENSE_BOTTOM_RADIOBUTTONS "Razılaşmanın şərtlərini qəbul edirsinizsə, aşağıdakı birinci variantı seçin. $(^NameDA) proqramını qurmaq üçün razılaşmanı qəbul etməlisiniz. $_CLICK"
!endif

!ifdef MUI_UNLICENSEPAGE
  ${LangFileString} MUI_UNTEXT_LICENSE_TITLE "Lisenziya Müqaviləsi"
  ${LangFileString} MUI_UNTEXT_LICENSE_SUBTITLE "$(^NameDA) silinmədən əvvəl lisenziya şərtlərini nəzərdən keçirin."
  ${LangFileString} MUI_UNINNERTEXT_LICENSE_BOTTOM "Razılaşmanın şərtlərini qəbul edirsinizsə, davam etmək üçün Razıyam düyməsini vurun. $(^NameDA)-nı silmək üçün razılaşmanı qəbul etməlisiniz."
  ${LangFileString} MUI_UNINNERTEXT_LICENSE_BOTTOM_CHECKBOX "Müqavilənin şərtlərini qəbul edirsinizsə, aşağıdakı seçim qutusunu işarələyin. $(^NameDA) proqramını silmək üçün müqaviləni qəbul etməlisiniz. $_CLICK"
  ${LangFileString} MUI_UNINNERTEXT_LICENSE_BOTTOM_RADIOBUTTONS "Razılaşmanın şərtlərini qəbul edirsinizsə, aşağıdakı birinci variantı seçin. $(^NameDA) proqramını silmək üçün razılaşmanı qəbul etməlisiniz. $_CLICK"
!endif

!ifdef MUI_LICENSEPAGE | MUI_UNLICENSEPAGE
  ${LangFileString} MUI_INNERTEXT_LICENSE_TOP "Razılığın qalan hissəsini görmək üçün Page Down düyməsini basın."
!endif

!ifdef MUI_COMPONENTSPAGE
  ${LangFileString} MUI_TEXT_COMPONENTS_TITLE "Komponentləri seçin"
  ${LangFileString} MUI_TEXT_COMPONENTS_SUBTITLE "$(^NameDA)-nızın hansı xüsusiyyətlərini qurmaq istəyirsiniz."
!endif

!ifdef MUI_UNCOMPONENTSPAGE
  ${LangFileString} MUI_UNTEXT_COMPONENTS_TITLE "Komponentləri Seçin"
  ${LangFileString} MUI_UNTEXT_COMPONENTS_SUBTITLE "$(^NameDA) xüsusiyyətlərindən hansılarını silmək istədiyinizi seçin."
!endif

!ifdef MUI_COMPONENTSPAGE | MUI_UNCOMPONENTSPAGE
  ${LangFileString} MUI_INNERTEXT_COMPONENTS_DESCRIPTION_TITLE "Təsvir"
  !ifndef NSIS_CONFIG_COMPONENTPAGE_ALTERNATIVE
    ${LangFileString} MUI_INNERTEXT_COMPONENTS_DESCRIPTION_INFO "Təsviri görmək üçün siçanı komponentin üzərinə gətirin."
  !else
    ${LangFileString} MUI_INNERTEXT_COMPONENTS_DESCRIPTION_INFO "Təsvirini görmək üçün bir komponent seçin"
  !endif
!endif

!ifdef MUI_DIRECTORYPAGE
  ${LangFileString} MUI_TEXT_DIRECTORY_TITLE "Quraşdırma yerini seçin"
  ${LangFileString} MUI_TEXT_DIRECTORY_SUBTITLE "$(^NameDA)-nı quraşdırmaq üçün qovluğu seçin."
!endif

!ifdef MUI_UNDIRECTORYPAGE
  ${LangFileString} MUI_UNTEXT_DIRECTORY_TITLE "Silmə yerini seçin"
  ${LangFileString} MUI_UNTEXT_DIRECTORY_SUBTITLE "$(^NameDA)-nın silinəcəyi qovluğu seçin."
!endif

!ifdef MUI_INSTFILESPAGE
  ${LangFileString} MUI_TEXT_INSTALLING_TITLE "Quraşdırılır"
  ${LangFileString} MUI_TEXT_INSTALLING_SUBTITLE "Xahiş edirik $(^NameDA) quraşdırılarkən gözləyin."
  ${LangFileString} MUI_TEXT_FINISH_TITLE "Quraşdırma tamamlandı"
  ${LangFileString} MUI_TEXT_FINISH_SUBTITLE "Quraşdırma uğurla tamamlandı."
  ${LangFileString} MUI_TEXT_ABORT_TITLE "Quraşdırma dayandırıldı"
  ${LangFileString} MUI_TEXT_ABORT_SUBTITLE "Quraşdırma uğurla başa çatmadı."
!endif

!ifdef MUI_UNINSTFILESPAGE
  ${LangFileString} MUI_UNTEXT_UNINSTALLING_TITLE "Qaldırılır"
  ${LangFileString} MUI_UNTEXT_UNINSTALLING_SUBTITLE "$(^NameDA) silinir, zəhmət olmasa gözləyin"
  ${LangFileString} MUI_UNTEXT_FINISH_TITLE "Silinmə tamamlandı"
  ${LangFileString} MUI_UNTEXT_FINISH_SUBTITLE "Quraşdırmanın silinməsi uğurla başa çatdı."
  ${LangFileString} MUI_UNTEXT_ABORT_TITLE "Silme dayandırıldı"
  ${LangFileString} MUI_UNTEXT_ABORT_SUBTITLE "Qaldırma uğurla başa çatmadı."
!endif

!ifdef MUI_FINISHPAGE
  ${LangFileString} MUI_TEXT_FINISH_INFO_TITLE "$(^NameDA) qurulumu tamamlandı"
  ${LangFileString} MUI_TEXT_FINISH_INFO_TEXT "$(^NameDA) kompüterinizə quraşdırıldı.$\r$\n$\r$\nQuraşdırmını bağlamaq üçün Yekun düyməsini vurun."
  ${LangFileString} MUI_TEXT_FINISH_INFO_REBOOT "$(^NameDA) quraşdırmasını tamamlamaq üçün kompüterinizi yenidən başlatmalısınız. İndi yenidən başlatmaq istəyirsiniz?"
!endif

!ifdef MUI_UNFINISHPAGE
  ${LangFileString} MUI_UNTEXT_FINISH_INFO_TITLE "$(^NameDA) Silinməsinin tamamlanması"
  ${LangFileString} MUI_UNTEXT_FINISH_INFO_TEXT "$(^NameDA) kompyuterinizdən silindi.$\r$\n$\r$\nQurmağı bağlamaq üçün Yekun düyməsini vurun."
  ${LangFileString} MUI_UNTEXT_FINISH_INFO_REBOOT "$(^NameDA) proqramının silinməsini tamamlamaq üçün kompüterinizi yenidən başlatmalısınız. İndi yenidən başlatmaq istəyirsiniz?"
!endif

!ifdef MUI_FINISHPAGE | MUI_UNFINISHPAGE
  ${LangFileString} MUI_TEXT_FINISH_REBOOTNOW "İndi yenidən başlat"
  ${LangFileString} MUI_TEXT_FINISH_REBOOTLATER "Sonradan əl ilə yenidən başlatmaq istəyirəm"
  ${LangFileString} MUI_TEXT_FINISH_RUN "&İşə sal $(^NameDA)"
  ${LangFileString} MUI_TEXT_FINISH_SHOWREADME "&Readme-ni göstər"
  ${LangFileString} MUI_BUTTONTEXT_FINISH "&Bitir"
!endif

!ifdef MUI_STARTMENUPAGE
  ${LangFileString} MUI_TEXT_STARTMENU_TITLE "Başlat Menyu Qovluğunu Seçin"
  ${LangFileString} MUI_TEXT_STARTMENU_SUBTITLE "$(^NameDA) qısayolları üçün Başlat Menyu qovluğu seçin."
  ${LangFileString} MUI_INNERTEXT_STARTMENU_TOP "Proqramın qısayollarını yaratmaq istədiyiniz Başlat Menyu qovluğunu seçin. Yeni qovluq yaratmaq üçün ad da daxil edə bilərsiniz."
  ${LangFileString} MUI_INNERTEXT_STARTMENU_CHECKBOX "Qısayollar yaratılmasın"
!endif

!ifdef MUI_UNCONFIRMPAGE
  ${LangFileString} MUI_UNTEXT_CONFIRM_TITLE "$(^NameDA) qaldırmaq"
  ${LangFileString} MUI_UNTEXT_CONFIRM_SUBTITLE "$(^NameDA) kompüterinizdən silinsin."
!endif

!ifdef MUI_ABORTWARNING
  ${LangFileString} MUI_TEXT_ABORTWARNING "$(^Name) Quraşdırıcısından çıxmaq istədiyinizə əminsiniz?"
!endif

!ifdef MUI_UNABORTWARNING
  ${LangFileString} MUI_UNTEXT_ABORTWARNING "$(^Name) Uninstall-dan çıxmaq istədiyinizə əminsiniz?"
!endif

!ifdef MULTIUSER_INSTALLMODEPAGE
  ${LangFileString} MULTIUSER_TEXT_INSTALLMODE_TITLE "İstifadəçiləri seçin"
  ${LangFileString} MULTIUSER_TEXT_INSTALLMODE_SUBTITLE "Hansı istifadəçilər üçün $(^NameDA) qurmaq istədiyinizi seçin."
  ${LangFileString} MULTIUSER_INNERTEXT_INSTALLMODE_TOP "$(^NameDA) proqramını yalnız özünüz üçün yoxsa bu kompüterin bütün istifadəçiləri üçün qurmaq istədiyinizi seçin. $(^ClickNext)"
  ${LangFileString} MULTIUSER_INNERTEXT_INSTALLMODE_ALLUSERS "Bu kompyuterdən istifadə edən hər kəs üçün quraşdırın"
  ${LangFileString} MULTIUSER_INNERTEXT_INSTALLMODE_CURRENTUSER "Yalnız mənim üçün quraşdır"
!endif

!if 0
  ${LangFileString} LANGDLL_WINDOWTITLE "Quraşdırıcı dili"
  ${LangFileString} LANGDLL_INFO "Zəhmət olmasa, dil seçin."
!endif
